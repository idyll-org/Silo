# Silo: AxCut to LLVM, with reference counting

**Silo** is Idyll's release runtime: `silo run` and `silo build`, or
`idyll run --release` and `idyll build --release`, compile a program with a
back end of its own, for production: the program is compiled all the way to
machine code by LLVM, runs on the native stack, and manages its memory by
reference counting, as the AxCut paper does. There is no bytecode and no
interpreter in the executable, and a collector only where a program can tie a
[cycle](#cycles), which counting cannot free.

The memory discipline is the paper's:

> Philipp Schuster, Marius Müller, Klaus Ostermann and Jonathan Immanuel
> Brachthäuser. _Compiling Classical Sequent Calculus to Stock Hardware: The
> Duality of Compilation._ Proc. ACM Program. Lang. 9, OOPSLA1, Article 142
> (April 2025). <https://doi.org/10.1145/3720507>. Artifact:
> <https://github.com/se-tuebingen/oopsla-2025-artifact-axcut>, whose
> `axcut/source/X86_64/Coder.idr` is the reference for what each statement
> emits.

Where this document says "the paper", it means that, and where Silo departs
from it the reason is given. Glade, Idyll's default runtime, is the other way
round -- bytecode, native code for the blocks the code generator can do, the
interpreter for the rest, and the collector the JIT and the debugger share --
and stays as it is, so the two can be measured against each other on the same
program.

**Status: built.** All of this design is in the code, but for one part:
[units](#units-a-module-at-a-time-and-kept) are not a module each, since Cut
does not say which module a definition is from. The measurements were taken as
each part was written, and are not dated: `binarytrees`, `rbtree` and
`wordfreq` are benchmark programs that are not kept here. Newer ones are in
`docs/BENCHMARKS.md` in Idyll's repository.

## Pipeline

```text
Cut ──cut::lower──▶ AxCut ──linearize──▶ linear AxCut ──emit──▶ LLVM IR (.ll)
                                                                  │ clang -O2
                                                     libsilo ──link──▶ executable
```

- A program comes to Silo as Cut, the IR Idyll's front end hands the back end
  (`docs/CUT.md` in Glade's repository), and `cut::lower` is shared with
  Glade: the same AxCut.
- **Linearize** (`crates/silo-llvm/src/linear.rs`) makes every copy and
  every drop of a reference explicit, which is the paper's discipline. See
  [Linearity](#linearity).
- **Emit** (`crates/silo-llvm/src/emit.rs`) writes LLVM IR as text. clang
  optimizes, compiles and links it; no LLVM library is linked into `silo`.
- **The runtime** (`crates/silo`, the static library `silo`) is the heap, the
  primitives, the effects that reach the world, stack segments, and the
  scheduler. It does not depend on Glade.

Primitives reach the runtime by one of three roads, and which one decides
what a loop costs. **Inline**: arithmetic and comparison -- of `BigInt`s too, while they
are small -- the length of an
array or a string, indexing an array, and reading or writing a `Ref` are
emitted as instructions, with the bounds check where one is needed
(`emit::inline_prim`). **An entry of its own**: `hash`, `==`, `stringIndexOf`,
`stringSlice`, `arrayPush`, `arrayConcat`, reading a top-level value and a
store of a reference into a mutable array take their arguments in registers
(`emit::direct`). **The generic road**: everything else
goes through `silo_prim`, which takes its arguments in memory and decodes
them from their descriptors.

Where the line falls is worth measuring rather than guessing. `binarytrees`
written against an arena spends one `Ref` write per node on its bump counter:
as a call into the runtime that benchmark took 1.36s, and emitted inline it
takes 314ms.

## Values

A value is a 64-bit word, represented as AxCut's `Rep` says: `Int`, `Float`
(its bits), an immediate (`()`, `Bool`, `Char`, sized integers, `Float32`, an
interned name's key), or a **reference** -- data, a closure, a string, an
array, a record, a `BigInt`, a `Ref`. Only references are counted. A value of a
type variable's type is counted when its descriptor, held in another name at
run time, says it is a reference.

In the paper a value of data or codata type is two words: a memory block,
which is null when there are no fields, and a tag or a method table. So a
nullary constructor and a closure that captures nothing allocate nothing, and
a `switch` reads its tag from a register. Silo keeps one word per value --
its generic code, its descriptors and the runtime's primitives all assume one
-- and gets the same effect by tagging the word:

| word          | is                                                                                                                        |
| ------------- | ------------------------------------------------------------------------------------------------------------------------- |
| `0`           | nothing: a continuation that returns natively (see [Frames](#frames-are-the-native-stack))                                |
| `x << 2 \| 1`  | an object with no block: `tag << 2 \| 1` for a nullary constructor, `table << 2 \| 1` for a closure that captures nothing |
| `n << 2 \| 3`  | a `BigInt` small enough to be a word: `n` in `-2^61..2^61`                                                                 |
| even, not `0` | the address of a block                                                                                                    |

Counting skips `0` and odd words, as the paper's `share` and `erase` skip a
null block.

**Small `BigInt`s.** A `BigInt` that fits is never a block, so each number
has the one form (`value::new_bigint`) and making one allocates nothing. The
second bit tells it from a constructor wherever a word is read without its
type -- `show`, `hash`, `==` -- and everything that reads a `BigInt` takes
either form. Arithmetic (`add`, `sub`, `mul`, `div`, `mod`, `neg`), the
comparisons, `toInt` and `toBig` on `BigInt`s -- or an `Int` beside one --
are emitted inline (`emit::big2`, `emit::big1`): when every `BigInt` operand
is small, the numbers are worked out in 64 bits, with LLVM's overflow
intrinsics and a check that the answer is small, and tagged again; anything
else -- a block, an overflow, an answer too big, a division by zero -- goes
to the runtime, which answers a small one's word when the answer fits. So
nothing wraps, and the answer is always the runtime's. Naive `fib 32` on
`BigInt`s took 2.0s with every one a block, and takes 25ms, against 20ms on
`Int`s.

## Blocks

```text
word 0   extra references: u32 (0: this is the only one) | length: u32
word 1   kind: u8 | flags: u8 | spare: u16 | meta: u32
         meta: a data value's tag, a closure's method table, a string's
         length in bytes
words    field descriptors, four bits each, sixteen to a word -- absent for a
         uniform block (an array, a string), whose one descriptor is in flags
fields
```

The count is the paper's: the number of references _besides_ one, so a fresh
block has 0 and "is this the last reference?" is a compare against zero. The
descriptors are what erasing a block needs to know which fields to release,
and what printing needs to know how to show them. A closure's `meta` indexes
the program's method tables.

The paper has one size of block, and chains an object with more fields than a
block holds through the block's last field. Silo has arrays and strings,
which want indexing in constant time, so blocks come in **size classes**
instead, one object to a block. Literals -- strings, big integers -- are made
once at start-up and held by a global that is never erased.

An array's block has **room to grow**: an array of `n` elements is given
`heap::array_room(n)` slots -- `n` itself up to 8, then the next of 12, 16, 24,
32, 48, ... -- so at most a third is spare. The room is a function of the
length alone, so no block records it and the free path works it out as it
does a block's size. `arrayPush` and `arrayConcat` **consume** the array they
grow (see `emit::consumes`): the linearization gives them a reference of their
own, sharing it first where the old array is still wanted, so a count of zero
inside them means nobody else can see the array, and the new elements go into
its room in place. Building an array a push at a time is linear, where copying
at every push made it quadratic.

### Acquiring and releasing, lazily

Freeing is the paper's, and it is what makes every operation constant work: no
erase ever walks a structure.

- **Erasing** a block with other references decrements its count. Erasing the
  last reference erases a step's worth of the block's own fields -- at most a
  fixed number -- there and then. A field whose block that was the last
  reference to is clean at once if it is a leaf, with nothing in it to erase
  (a string, a big integer, a constructor of numbers); anything else goes on
  the _pending_ list **with its fields still in it**, as does the rest of a
  block bigger than a step. So erasing one block never goes on to erase what
  it held, and what that held: a list of a million nodes is still taken apart
  a node per acquisition.
- **Acquiring** a block for a `let` or a `new` first erases some fields of a
  pending block -- at most a fixed number, so a big array is worked through
  across many acquisitions, and for a block bigger than that as many as it has
  room for, so that making one big array after another erases them as fast as
  it makes them -- and a pending block whose fields are all erased is clean.
  An array of numbers has nothing in it to erase. Then it takes a clean block of its size class if there is one,
  working through more of the pending list while there is not, and fresh
  memory last.
- **The fast path.** When an acquisition has nothing to do but take a clean
  block -- nothing pending, no trace marking or sweeping, no collection or
  trace due sooner, no leak check or memory count -- the runtime says so with
  a _budget_ in the heap, the number of blocks that may be taken before
  anything could be due. While it lasts, emitted code takes a clean block
  from its list itself, and puts a block whose fields were moved out back on
  its list itself, without calling the runtime (`@mw.acquire`, `@mw.clean`).
  Anything that gives an acquisition work takes the budget back.
  `SILO_SLOW_ALLOC` turns it off.
- **Loading** fields in a `switch` or an `invoke` (the paper's `release`):
  when the block's count is 0, the fields move out -- nobody else can see them
  -- and the block is clean at once, with no counts touched; otherwise the
  count is decremented and each field loaded is shared.

The paper erases a block's old fields when the block is reused, which with one
size of block means every freed block's fields are erased in the end. With
size classes a block could wait for a class nothing allocates from, holding
what it points to -- so the pending list is one list for every class, and
every acquisition works on it: the lag between a structure becoming garbage
and its memory being reusable stays bounded, and no single operation does
more than a constant amount.

## Linearity

After linearization every name is used exactly once. In the paper's terms (its section on memory management, and `Coder.idr`'s
`codeWeakeningContraction`): a `substitute` that names a variable _n_ times
shares it _n_ − 1 times, and one that leaves it out erases it -- contraction
and weakening. What each statement then does:

| statement           | consumes                                                                                     |
| ------------------- | -------------------------------------------------------------------------------------------- |
| `substitute [x, y]` | the whole environment: names it repeats are shared, names it leaves out are erased           |
| `let z = K(x, y)`   | its fields, which are stored in an acquired block                                            |
| `switch x`          | the scrutinee: an arm loads its fields (release, above)                                      |
| `new f {…} [x]`     | its captures, stored in an acquired block                                                    |
| `invoke f#m`        | `f`: the method loads its captures (release)                                                 |
| `jump L`            | the environment, handed to `L`                                                               |
| `extern p(x)`       | nothing: a primitive borrows its arguments; ones not needed after are erased once it returns |

This AxCut reads what it names rather than consuming it (see `axcut`'s
`Statement::Let`), and its `substitute` does not list every name, so
the linearization pass does the paper's accounting at every statement: it
shares a name where it is used again after something consumes it, and erases
it where it is not used again at all. After the pass the program is linear,
and each statement consumes as in the table.

### Reuse: functional but in place

Counting at the last use says, the moment a `switch` takes a block apart,
whether it was the last reference -- `release` already asks, to hand the
fields over without a count moving. With that known, a block about to go back
to the runtime can instead be built in, as Koka's Perceus does ("FBIP":
functional, but in place):

```text
def inc (xs: ptr; k: ptr) =
  <xs | case { Nil => <Nil | k>;
               Cons(x: i64, rest: ptr) =>
                 prim add(x, 1; μ̃ y: i64.
                   inc(rest; μ̃ ys: ptr.
                     <Cons(y, ys) | k>)) }>    -- built in the cell just taken apart
```

The linearization pass pairs them. An arm that takes apart a block of _n_
fields, from a `switch` that consumes its scrutinee, binds a **reuse token**;
the first `let` of _n_ fields on each path out of the arm -- the same size of
block -- builds in it. `release` makes the token the scrutinee's block when it
was the last reference, its fields now the arm's, and nothing when it was
shared (the count goes down and the fields are shared, as always). A `let`
given a token writes every word of the block it holds, and acquires one only
when it holds none. A path out of the arm that builds nothing that size gives
the token back (`clean`) where it parts from the paths that do, so the memory
is held no longer than it could be used.

So `inc` over a list it holds the only reference to rebuilds it in place: two
passes over a thousand cells acquire the thousand and nothing more, where they
acquired three thousand before. A list still held elsewhere is copied, as it
must be.

The rest of what Perceus does is here too, and each piece was measured on a
red-black tree taking 4.2 million insertions (`rbtree`):

- **Across a call.** A block built after a non-tail call returns -- a tree's
  node built around what the insertion into one of its subtrees answers -- is
  built in the frame's code. The token rides in the frame as one more
  capture, an `i64` nobody counts; a frame erased without being entered gives
  it back. Frames are entered once, so this is safe where a
  closure's code, which may run any number of times, is not. A frame built
  as an object -- stored rather than called, as a `handle`'s continuation
  is -- gives its token back as it is built, and carries none: erasing an
  object cannot tell a token from an `Int`, so one dropped unentered, as a
  clause that never resumes drops that continuation, never freed the token,
  and a trace later swept it as garbage, giving up fields long since freed.
- **Per arm.** An arm that still wants the scrutinee -- it returns it, or a
  decision tree tested it and an arm uses it whole -- _keeps_ it, borrowing
  the fields it uses, while every other arm consumes it and can build in its
  block. Deciding for the whole `switch` at once shared the scrutinee first if
  any arm wanted it, and then no arm could reuse it.
- **Drop-reuse.** Where a kept scrutinee dies on a path that builds a block its
  size, it becomes a token there: its references to its fields are given up
  and its block is built in, if it was the last reference.
- **Reuse specialization.** A `let` building in a token it knows the origin of
  writes only what changed: not the first word, not the constructor or the
  descriptors when they are the same, and not a field whose new value is what
  was loaded out of that slot.
- **Matches that can consume.** Reuse depends on how a front end compiles a
  `match`. A decision tree never backtracks, so nothing keeps the scrutinee
  alive to backtrack with; a chain of failure objects captures every
  scrutinee and makes reuse impossible under a nested pattern. A `match` on a
  tuple written out that binds the elements and never builds the tuple leaves
  no tuple for the fields to be shared with.

Two things outside this pass matter as much. Inlining: where the rebalancing
an insertion calls is inlined at the call, it builds in the node the
insertion took apart rather than giving it back for the rebalancing to ask
for another. And tail recursion modulo context's hole is filled inline
(`SetField`) rather than by a runtime call.

Taken together, the idiomatic insertion -- nested patterns, a `balance` per
side -- went from 1.27 billion blocks acquired and 22 seconds to 8.4 million
and 1.6 -- two blocks per insertion, where the leaf is one. `IDYLL_NO_REUSE`
builds the same program without reuse, to measure what it is worth.

### Borrowing

A parameter a function only reads -- switches on, hands to primitives, passes
on to another reader -- is _borrowed_, after Lean 4 (Ullrich and de Moura,
_Counting Immutable Beans_, IFL 2019): the caller keeps its reference, and
the callee counts nothing, not even the fields it walks into. Which
parameters are borrowed is worked out over the whole program
(`linear::program`): every one starts borrowed, and becomes owned when its
function consumes it -- builds it into a block, captures it, passes it to an
owner -- or could build in its block. Only from borrowed to owned, so it ends.

Lean has a caller that hands a borrowed parameter a value it will not use
again give it up after the call. For `check (build n)` that walks the tree
twice -- once to read, once to free -- where a callee that owned it would
have freed each node as it read it: binarytrees ran 15% slower. Such a call
goes instead to a **copy** of the function that owns those parameters, made
once for each set of them some caller needs and linearized like any other;
its recursive calls on what it owns go to itself. A copy no one calls in the
end is not emitted.

A non-tail call's frame, in a function whose activation no handler can
capture (`Program::pure`), runs before the function's caller goes on, so it
lends what the function borrowed rather than counting it in.
`IDYLL_NO_BORROW` builds everything owned, to measure what this is worth.

## Cycles

Counting misses a cycle: two blocks that hold each other keep each other's
count above zero once the last reference from outside has gone. So a program
that can tie a knot is built with a collector for what counting cannot free,
and the build chooses which:

- **concurrent tracing**, the default (`crates/silo/src/trace.rs`): a
  mark-and-sweep of the thread's heap, marking on a thread of its own while
  the program runs, which frees every garbage cycle and stops the program
  only to take its roots;
- **trial deletion**, with `IDYLL_CYCLES=trial` for any build
  (`crates/silo/src/cycles.rs`): no thread, no barrier, and nothing that
  changes as the program runs, for where a background thread is not wanted; it
  misses one kind of cycle, and a large cycle is one long pause.

Counting does everything else under either: it frees what dies the moment it
dies, and reuse is untouched. The collector only frees what counting left.

**Emitted only where it can matter.** A cycle needs a store of a reference
into a block that already exists, which is `setRef` or a write into a mutable
array; everything else a program builds is built bottom-up and points only
backwards, and `setField` -- which destination-passing uses to fill a hole --
writes something newer than what it writes into. `emit::ties_knots` looks for
those two primitives _and at what they store_, since a standard library may
build every string it prints in a mutable array of bytes, and a byte cannot
point at anything. A program without one defines `@silo_cycles` as zero: no barrier, no
candidate test, and no collector of either kind. One with one defines it as 1
for trial deletion or 2 for tracing, and is emitted for that one alone.

### Concurrent tracing

Trial deletion asks a local question -- would this subgraph still be held if
its own references were taken away? -- and that is why it needs no roots and
why it has its two limits: it only asks of blocks it has seen let go of, and
it must answer in one pause. A tracer asks the global one -- what can the
program still reach? -- which every cycle, of any size and however it came to
be garbage, fails. What it needs is the roots, and a way to keep tracing while
the program changes the heap under it.

**When.** A heap starts a trace once it has grown, since the last one ended,
by as much as that one found live -- from 4,096 blocks. A trace walks what is
live, so this keeps its work in proportion to the program's. It is measured
from what the trace marked, not from what is in use when it ends: that
counts as live the garbage made while it ran, which only the next trace can
free, and every trace would wait longer than the last. And a heap with no
block a cycle could run through in use -- no `Ref`, no mutable array that may
hold references -- has no cycle to find, however large it is, and skips the
trace: a program that can tie a knot by what it is compiled from, and never
does, never marks its heap. A heap is a green thread's (`crate::ctx`), and so
is a trace: each thread's heap is traced on its own, with its own roots,
which is what one heap per thread -- nothing shared, everything that crosses
copied -- makes possible.

**The roots, and the one pause.** A trace starts inside `silo_acquire`
called from compiled code, before the new block is taken: the one point at
which every block the program has made is written whole. (The runtime's own
allocations never start one: a parcel being unpacked, or an array being
filled, is half made in between.) There the program stops while its roots are
taken:

- the native stacks it runs on, scanned conservatively: the OS thread's stack
  below where the program began, for one that never spawns, and every
  segment the thread has -- running, parked, or a continuation's -- from
  where it stopped to its base, with the callee-saved registers written out
  first. A word is taken for a reference if it points into a block of this
  heap: a block's start is known from a bit set when it is first carved out
  of a chunk, and a block never moves, splits or merges -- a size class is a
  word count -- so a pointer into the middle of one finds it;
- what the context holds of the heap's: top-level values, literals, a
  transaction's writes, the spill area, what the leak check keeps;
- the blocks waiting to be erased, and what each still holds: they are dead,
  and counting frees them, but the tracer must not free under it what they
  will give back.

No stack map is needed. Counting never moves a block, so a word that only
looks like a reference costs nothing but keeping what it seems to point at
until the next trace.

**Marking, while the program runs.** One thread marks for the whole process,
a heap at a time. Marks are bits beside each chunk, not in the block, since the
program writes a block's header as it builds one. A block's fields are read by
their descriptors, and every word the marker follows is first checked to be a
block of the heap: it reads blocks the program may be rewriting -- a dead one
being reused, a token whose fields were taken -- and a word read half-changed
can then only mark too much, never lead it astray.

**What the program does meanwhile.**

- _New blocks are black._ A block made after the roots were taken is marked
  as it is acquired, in a chunk the trace knows; one in a chunk made since is
  new by where it is.
- _A barrier before every overwrite_ (snapshot at the beginning: Yuasa's). A
  store into a block that already exists logs the reference it replaces,
  while a trace is marking: `setRef`, `setField`, the reuse of a dead block
  -- which logs the fields it had and is blackened, being a new block now --
  and the runtime's writes in place (`silo_st_set`, an array pushed or
  concatenated into its room, a record updated in place, a handler's target).
  So whatever was reachable when the roots were taken is marked, however the
  program rearranges it after. Outside a trace the barrier is a load and a
  branch, in a program that can tie a knot and nowhere else.
- _Nothing freed is handed out again while marking._ What counting frees then
  waits, unused, until the marking ends, so the marker never reads a block
  that has become another.

**The end.** Once the marker has done all it was given, the program's thread
marks what it has logged since and ends the marking: what it logged is a
batch at most, and waiting instead for a moment when it had logged nothing
would wait forever on a program that keeps rewriting its `Ref`s. And if the
program has allocated as much as was live before the marker is through --
the marker is behind, or busy with another thread's heap -- the program's
thread stops it and finishes the marking itself, so that a trace ends however
busy the marker is, and what it holds back meanwhile is bounded. Then a
sweep, on the program's thread, a slice per allocation. An unmarked block in the heap as it was is garbage -- nothing
reached it when the roots were taken, and nothing can reach garbage after --
and every such block is either in a cycle or held only by one. The sweep
first finds them all, then for each gives up its references to blocks that are
live (counting frees those that were held only by garbage), lets go of what
it held outside the heap (a continuation's segments, a compact's region, a
thread or a `TVar`), and frees it. The memory comes back once the sweep is
through, so that no address one garbage block names is handed out while
another may still name it.

**Tokens.** A reuse token -- a dead block kept to build the next one in -- is
never in a closure: a frame built as one gives its token back first (see
"Across a call" above), so a closure's `Int` fields are numbers to the trace
like any other's. A token lives only in a frame on a stack, which is scanned
conservatively, or in a shadow record, which a discarded continuation gives
up.

**What it costs.** For a program that cannot tie a knot, nothing. For one that
can: a bit set as each block is carved from a chunk; the barrier's load and
branch at each store into a block and each reuse; during a trace, a mark at
each allocation and the memory counting frees held until it ends; and the
marking itself, on another core. Against trial deletion it also saves the
test at every decrement of a mutable block.

Measured against trial deletion on the Windows desktop, best of five whole
runs:

The benchmarks run the same under either, `binarytrees`
13% faster under tracing for the test it leaves out: they tie no knot at run
time, and no trace starts. Where knots are tied:

| program | trial deletion | tracing |
|---|---|---|
| two million knots, each let go of at once | 187 ms | 107 ms |
| a live ring of 200,000 `Ref`s, a million knots made and let go of around it | 249 ms | 67 ms; the longest pause 0.007 ms against 4.1 |
| the same, twenty million knots | 2.0 s | 1.3 s |
| knots made a million frames deep in a recursion | 45 ms | 44 ms; the longest pause 4.6 ms, scanning the stack |

A pause is what its roots take, and so it grows with the stacks: a frame a
few words, a million of them a few milliseconds. A program that holds its
`Ref`s to the end and makes no cyclic garbage has traces that find nothing,
on the marker's core; the next waits for as much allocation as the last one
marked.

What tracing pays for that is memory. It frees garbage a trace at a time,
where trial deletion frees a knot as soon as it looks at it: under a stream
of cyclic garbage the heap holds what was made since the last trace, and the
last program above peaks at 47 MB where trial deletion keeps to 26.

**What it does not catch.** A cycle that runs through the frames of a
suspended continuation -- a `Ref` holding a continuation whose frames hold the
`Ref` -- is kept: a continuation's stack is scanned as a root, not as
something garbage could hold. Trial deletion does not see through a
continuation's frames either.

### Trial deletion

What needs no roots at all is **trial deletion** -- Bacon and Rajan,
_Concurrent Cycle Collection in Reference Counted Systems_, ECOOP 2001 -- and
`crates/silo/src/cycles.rs` implements it: buffer each block whose count goes
down without reaching zero, then mark its subgraph gray while subtracting the
references that come from inside it, scan to restore everything an outside
reference still holds, and free what is left white.

**What a program that does pay, pays.** The test before the call is inline and
is one mask and one compare against a constant: a block is worth keeping only
if it is a `Ref` or a mutable array -- marked as such in word 1 when it is
built -- and only the first time its count goes down, since it stays coloured
until a run looks at it. Both questions live in the same word, so both are
asked at once.

**Pauses.** A run takes 64 candidates and walks at most 6,000 blocks; past
that the mark pass stops and puts back exactly what it took, which is possible
because it recorded every block it coloured and undoing is that walk
backwards. Once started the collector keeps going, one bounded run per
allocation, until the buffer is empty -- the program runs between one run and
the next. That holds a pause under a millisecond: 0.35 ms while freeing 10.4M
blocks of small cyclic garbage, 0.18 ms freeing 1.0M.

A cycle _larger_ than the budget is the exception, and it is inherent: what a
run proves garbage is freed in that run or the proof is lost, so one cycle of
100,000 blocks is one pause of about 11 ms. Such a candidate is set aside and
walked with no budget only once the heap has doubled, so the pause is paid for
by a doubling's worth of allocation and the memory is bounded rather than held
to exit -- 111 MB on a program that makes 640 MB of giant cyclic garbage.
Bounding it properly would mean marking incrementally, which means a write
barrier, which is what a program built for tracing has.

**What is still not caught.** Only a `Ref` and a mutable array are buffered.
A cycle whose `Ref` is let go of while the cycle is still live, and which
becomes garbage later when something that is not a `Ref` is let go of, is
never noticed and leaks as every cycle did before. Buffering every decremented
block -- the published algorithm -- closes that hole and costs 11% of
`wordfreq` and 27% of `binarytrees` on programs that make no cycles at all.

## Calling convention

Every block that is entered from elsewhere -- a definition, a method -- is an
LLVM function in the `ghccc` convention, taking its parameters (the
environment) as `i64`s and returning `i64`. Everything inside it -- a
`switch`'s arms, an `extern`'s continuations, a `substitute` -- is basic blocks
and SSA renaming: `substitute` emits no moves at all.

A `jump` and an `invoke` are `tail call`s. `ghccc` has no callee-saved
registers and passes everything in registers, so LLVM makes every such call a
jump -- on Windows too, where `tailcc` with `musttail` is not supported. It
passes ten arguments in registers; a block with more takes the rest from
`silo_spill`, a thread-local area the caller fills just before the jump.

On aarch64 the convention is `tailcc` instead. There LLVM gives a `ghccc`
function no prologue -- GHC keeps its own stack -- so the link register is
never saved, and it makes no `ghccc` tail calls: a `tail call` became `bl`
then `ret`, and the `ret` returned to itself for ever. `tailcc` functions
have ordinary prologues, and LLVM guarantees their marked tail calls on
aarch64. The emitter is told which (`silo_llvm::CallConv`); the IR is
otherwise the same, but for how many arguments a call has.

`tailcc` passes eight arguments in registers on aarch64, and a block with more
takes the rest from the spill area there too, so nothing is ever passed on the
stack. `tailcc` would pass a ninth and a tenth there, and LLVM's aarch64 back
end gets that wrong (clang 22). The callee owns what it is passed on the stack
and pops it, sixteen bytes at a time; a caller passing one word is laid out as
if the other eight bytes were still its own and keeps a local in them, which
the callee's tail call to a block of two such words overwrites -- a value
live across a call of nine words came back as an address. At `-O0` the caller
also fails to take the stack pointer back after the callee has popped, and
reads everything afterwards sixteen bytes out.

Reference counting is calls to small helpers the module defines (`mw.share`,
`mw.erase`, and forms that look at a descriptor first), which LLVM inlines where
it pays: emitting the checks at every site made the standard library's module
several times the size.

A method's function takes the object itself first, then the arguments, and
loads its captures from the object -- releasing it, as above. The method knows
how many captures it has and so how its block is laid out, where the call site
knows neither; the paper's `invoke` is likewise a jump through the method
table, with the loading done by the method's code.

### Frames are the native stack

The lowering (`cut::lower`) marks the continuation a function makes for its
own non-tail call as a **frame** (`axcut::Program::frames`). Where a frame is used for nothing but the continuation of the
one call it was made for, it is never built: the call is an LLVM `call`, the
frame's captures are values live across it, and the frame's method is the code
after it, with the call's result as its argument. The callee receives a null
continuation -- _return natively_ -- and invoking that is `ret`. A function
reached by a tail call passes its own continuation on, so a `ret` anywhere
returns to the nearest native call.

A frame used any other way -- captured, stored -- is built as an ordinary
object, and invoked through its method table as any other continuation is.

A frame's code is one function (`@mw.F.…`) that each call site tail-calls after
its native `call` returns, so a frame reached from many places is emitted once.

The native stack runs deep: `main` runs on a segment whose reservation is large
(committed as it is touched), since non-tail recursion over a long list is
ordinary functional code.

## Effects: stack segments

Effects arrive as evidence passing (see `cut::lower`): a tail-resumptive
clause is an ordinary call, and a general one uses four primitives -- `Enter`
where `handle` begins, `Detach` where an operation captures the continuation up
to its handler, `Reattach` where the resumption puts it back, and
`Once`/`TakeOnce` for one-shotness.

On the native stack those are switches between **stack segments**:

- `Enter` runs the handled body on a segment of its own. When the body returns,
  the segment is finished and control is back on the handler's. How large its
  stack is, see "The first segments on `main` are large" below.
- `Detach` suspends the body's segment where it is, and runs the rest of the
  operation -- building the resumption, calling the clause -- on the handler's
  segment. The code after it is compiled as a function of its own, which the
  runtime calls there.
- `Reattach` switches back to the suspended segment, and runs the code after it
  there -- which is where invoking the operation's continuation is a `ret` into
  the frames the segment kept.

Switching is `corosensei`'s: stackful coroutines, with guard pages, and on
Windows the thread information block kept in step so that stack probes work.

The emitted code packs the code after each of the three as a closure of one
argument (what it captures: the names free in it), calls `silo_enter`,
`silo_detach` or `silo_reattach` with it, and returns natively with what
the runtime answers. The runtime calls such a closure back through
`silo_invoke1`, which the module defines, since methods are in `ghccc`.

**A segment ends where its `handle` does.** In AxCut the code after a `handle`
is part of the continuation the code inside it is given, so a segment told to
run "what follows" would run the rest of the program, and handlers in a loop
would pile up a stack each. What the lowering does say is where the value of
the whole `handle` goes: it puts that continuation in the target `Ref` before
`Enter`. So `silo_enter` takes it out and leaves `0` -- return natively --
in its place. When the value is produced, whichever stack produces it returns,
the segment is over, and the emitted code asks the runtime for the
continuation it took (`silo_after`) and gives it the value: a tail call, on the
stack the `handle` began on, with nothing of the `handle` left there. Before
this, a program that handled in a loop slowed down as it went, with an
unfinished segment for every turn; and while the runtime called that
continuation itself, from `silo_enter`, it left a frame for every turn, and
three and a half million overflowed the stack.

**The first segments on `main` are large.** A segment's stack is 256 MiB, a
green thread's size, but up to eight at a time of those on `main` have a
gigabyte, as `main` itself has. So recursion goes as deep inside the handlers
a program puts around its work as outside them; when every segment was 256 MiB,
a program whose entry ran under a handler overflowed at a quarter of the depth
it reached without one. Those handlers are entered first and stay, one for each
effect the program answers, and eight leaves room for several. A segment made
while eight large ones are in use -- a ninth handler nested, or one entered
while that many continuations are kept -- has 256 MiB. Not all are large
because a program may keep continuations by the thousand, each a segment with a
frame or two on it: Windows takes twelve seconds to make twenty thousand
gigabyte stacks, and 0.6 to make as many of 256 MiB, and four times as many of
those fit in the address space. A large stack is kept, once made, until the
program ends, with what memory it has touched, and is the first to be used
again. Where the system refuses one,
a 256 MiB one does instead: Linux counts the whole of a stack against a limit
on the address space (`ulimit -v`), and against what may be committed when
overcommit is off, though memory is used only as it is touched.

**A clause that resumes last is resumed by its handler.** The handler runs a
clause from its `drive` frame, on its own stack, and a resumption called there
would drive the continuation from a new frame above the clause's -- one more
for each operation of a handler in a loop, each only handing back what the one
above answers, until the stack ran out: at ten million operations, of a
clause that does more than resume with a value -- one that does only that is
called at the `perform`, and resumes nothing. So the `drive` frame says, on
the stack's level, where the shadow chain was as the clause began;
`silo_reattach`, finding it as it was, for the same handler, hands
the continuation back to that frame with a word no value is, which every frame
between returns unchanged, and the frame drives it itself. The chain says
nothing is still to run between them because every non-tail call of the
emitted code links a record into it, in a program that can capture a
continuation, whether its frame holds anything or not, and so does
`silo_enter`.

**An abandoned continuation gives up what its frames hold.** A continuation
never resumed is discarded when its stack object is erased, without unwinding:
the native frames on its segment have no maps saying which slots hold
references, and nothing on them runs again. What they hold across a call is
what they need when it returns -- a frame not built, waiting on the call -- so
around such a call the emitted code links a record of those values, each with
its descriptor, into a chain kept for the segment it runs on, and unlinks it
when the call returns (`crates/silo/src/shadow.rs`). A segment that suspends
keeps its chain's head; a discard walks it and gives up every value on it
before the stack goes back. The runtime links records of its own where one of
its frames holds something across emitted code: `silo_enter` holds the
continuation a
`handle`'s value goes to. Only a program that performs an operation of a
general handler -- the only way to capture a continuation -- makes records at
all, so one that does not pays nothing; one that does pays a few stores and a
load around each non-tail call.

The segments themselves are given back, including those nested inside the
continuation. An operation that passes an inner handler on its way out
suspends the inner segment from a `drive` frame on the outer segment's stack,
and a frame that is never unwound would never free what it held, so while the
suspension lasts the inner segment is parked in the thread's context instead.
The continuation carries the segments parked during its suspension; a discard
frees them with it, and a resumption hands them back to their frames, from the
outside in. `SILO_LEAKS` reports how many segments are still live at exit.

## Threads

A green thread is a segment too (`crates/silo/src/sched.rs`), and `main` is
one. The scheduler runs the ready threads in turn, each until it waits: on a thread it
awaits, on an empty channel, in a transaction's `retry`, or by yielding. A
thread that waits inside a `handle` suspends every segment it has, out to the
scheduler, as an operation performed further out does, and resumes as one.
A failure in a thread other than `main` fails only that thread; `await` fails
with its message.

Threads run **M:N over OS threads**: a worker per core takes ready threads off
one queue, and a thread runs on whichever worker picks it up. The workers
besides the one `main` starts on begin with the first `spawn`, so a program
that never spawns never has a second OS thread.

**A call into the world that waits** -- a socket's accept or read -- would
hold up the worker that made it, and enough of them (a server's connections,
each reading) would leave none to run the thread that answers. So a thread on
the scheduler hands such a call to an I/O thread and parks
(`sched::blocking`); the I/O thread makes it and puts the thread back to run.
One is started whenever a call finds none of them free, and a thread waiting
on a call is not deadlocked, whatever else waits. Glade does the same.

**A sleep** waits on a timer rather than on a worker (`sched::sleep`): the
thread parks with the time it wakes at, and one timer thread, started by the
first sleep, puts each sleeper back to run when its time comes. A sleeper is
counted with the calls, as a thread that will wake, and a cancel takes it off
the timer at once.

**A cancel** (`threadCancel`) asks a thread to stop. It fails at its next
operation that the runtime answers, or at a safe point (see **Preemption**
below) if it makes none, and one that is waiting is woken to fail. While a
release runs, the cancel is held off, but not for ever: sixteen ticks of the
preemption timer after a safe point first finds the thread cancelled there, the
release is ended.

**Releases** (`threadDefer`) are kept on the context's
release stack (`Ctx::exits`), each a reference the context holds and a root
of the thread's trace. They run where the thread ends (`sched::wind_down`).
A thread that returns runs them on its own coroutine before it finishes. One
that fails runs them right there, on top of the frames that failed, which
nothing will resume: `fail_thread` winds down first and parks to fail after.
A release that fails comes back through the same door and the rest run from
there, so the thread ends with its first failure. `main`, and a program that
never spawns and so has no scheduler, run theirs the same way before the
process exits (`sched::last_rites`).

**Sockets** belong to the thread that opened them. Each context has an owner
token, and `sched::blocking` makes a call under it (`cut_rt::net::owning`).
A parcel notes the sockets in what it lifts and hands them to the thread that
opens it, and a region hands what it takes in to nobody. A thread that ends
closes what it still owns, after its releases.

**A heap per thread** (`crates/silo/src/ctx.rs`), so counting needs no
atomics and no two workers ever touch the same block. What crosses between
threads is copied (`crates/silo/src/parcel.rs`): the function a thread is
spawned with and everything it captures, a message, a thread's answer. Sharing
inside a value is kept, so what was a DAG arrives as one. A `Ref`, a mutable
array or a continuation is refused, with the message Glade gives.

**A compact region** (`crates/silo/src/region.rs`) is the exception: memory
outside every heap, which any thread reads in place. `compact` copies a value
into one, and refuses what may change or holds code. A block in a region has a
bit in word 1 that says so, and a count biased far above where an ordinary
block's usually is. Sharing or erasing a block compares its count with a floor
below every region block's, and only past it asks the bit -- an ordinary block
may be shared that often too -- and a block in a region moves the region's own
count, which is atomic, in its place. The region is freed whole when the last
reference into it goes. Only a program that makes a region, or a `TVar`, is
emitted with that test. Past the floor a share the runtime makes, or one such
a program makes, also checks the count has room for another reference, and
stops the program rather than let it wrap round to "the only one".
Every reference a program holds to a block in a region is counted on the block
and on the region both -- the one a `Compact` holds, and the one a `TVar` read
gives, among them -- so a block's count stays about where it was made, however
long the region lives. To the collector of trial deletion a block in a region
is a leaf: it is in no cycle, and a garbage cycle that held one lets go of it
as of a string.

**Waiting.** A thread that waits says why in its context and suspends, and
the worker files it where what it waits for will find it, or puts it straight
back if that is already there. So a wake-up cannot fall between a thread
deciding to wait and its waiting.

**A lock per thing, not one for everything.** A channel has its own, as a
`TVar` does, and its handle holds the address of it, so a send and the receive
it answers touch that channel and nothing else; the scheduler's lock is taken
only to put a woken thread back on the queue. The order is always the
channel's or the `TVar`'s first and the scheduler's after, never the other way
round, which is the whole of what keeps them from holding each other up --
so a worker files a parked thread before it takes the scheduler's lock, not
under it.

**Transactions** keep a version per `TVar`, which a commit bumps. A read of
one written since the transaction began is a conflict, and the transaction
runs again; a commit checks that every version it read is as it was and
publishes its writes, having locked the cells it touches -- in address order,
so two commits cannot hold each other up. Transactions over different `TVar`s
never meet at all.

A `TVar`'s handle holds the address of the cell, so reading or writing one is
no lookup; a handle copied to another thread carries the same address. What it
holds, when that is a word and nothing more -- an `Int`, a `Bool` -- is kept
as it is, so a transaction over numbers allocates nothing to commit. Any other
value is kept in a compact region: a read copies nothing, and a write copies
only what the region does not hold already, until the region has grown to four
times what a fresh copy takes and a new one is started.

**Stacks are pooled.** A segment's or a thread's stack is reserved memory with
guard pages, which is most of what making one costs, so a finished one is kept
to be used again: a few per thread for segments, and on `main` the large ones
besides; a couple per core for threads. A program whose every transaction is a
`handle` spent eight times longer making stacks than working before this.

What a thread's context holds, it reaches through one accessor that is never
inlined (`ctx::get`). A thread that waits can carry on on another OS thread,
and an address that a compiler kept from before the wait would be the old OS
thread's. For the same reason the emitted code asks the runtime for the spill
area rather than reading a thread-local of its own.

`IDYLL_THREADS` sets how many workers there are, for either runtime; unset,
there is one per core. `SILO_LEAKS` asks Silo for what the program left
behind at exit, as `glade run --gc-stats` asks Glade about its collector.

**Preemption.** A thread that neither waits nor finishes gives way at a
**safe point**: a byte the emitted code reads at the entry of every definition
and every method, which is to say on every loop, since a loop in AxCut is a
jump to one of them. A timer sets the byte every few milliseconds, and only
while a thread is waiting for a core, so the usual answer is a load and a
branch not taken; the thread that acts on it clears it, and goes to the back
of the queue. The load is `volatile`: LLVM turns a self-tail-call into a loop,
and an ordinary load of a byte nothing in the loop writes would be hoisted out
of it, which is exactly the loop that has to be interrupted.

The thread that starts the program waits for `main`'s answer rather than
running threads itself. Otherwise a worker still inside a thread that never
waits would hold the answer up, and the program would end no sooner than that
thread did.

## A program that cannot spawn pays for none of this

Whether a program can ever have a second thread is plain in the program: it
spawns one somewhere, or it never does, and `silo_llvm::emit` looks before
it writes anything. A program that never spawns gets:

- **no safe points** -- nothing can be waiting for a core, so the check and
  its branch are not emitted at all;
- **a spill area of its own**, an ordinary global, rather than something the
  runtime looks up per thread;
- **one context in a static**, with no thread-local and no lookup: reading it
  is a load, and it can be inlined, since nothing can move between OS threads;
- **no scheduler**: `main` runs on the thread that called it, and no worker,
  timer or coroutine is made for it.

The emitted module says which it is in `@silo_threaded`, and the runtime
reads it.

Counting itself is never atomic, in either kind of program: a block belongs to
one thread's heap, and what crosses between threads is copied, so there is no
block two threads can count at once. The only atomics are a compact region's
count, and the scheduler's own bookkeeping -- what `await` has to hand back,
what a channel holds, what a `TVar` holds -- which is shared by nature.

## Units: a module at a time, and kept

A program is compiled as many LLVM modules, or **units**, each of at most about
two megabytes of functions (`silo_llvm::UNIT`). One LLVM module is what LLVM
handles worst, and units compile on every core. They are files beside the
executable: `<program>.ll`, the first, holds the tables and the entry points,
and the rest are numbered, `<program>.1.ll`. The LLVM IR is removed once it is
compiled, unless `SILO_KEEP_IR` is set.

The emitter can do better, and make **a unit for each module of the program**
-- `Std.Collections.Vector`, `App.Main` -- so that an edit to one module
changes that module's units and no others. A definition of AxCut has a place
to say which module it was written in (`axcut::Def::module`). But every program
comes to Silo as Cut, and Cut does not say, so today a program is divided by
size alone.

**An object is kept, and compiled again only when its unit's text has
changed**: beside the objects, `<name>.units` says what text each was compiled
from. So a unit's text has to be the same whenever what it is made from is,
which is why nothing in it is numbered across the program:

- a function is named for its definition, `@mw.L.<module>.<name>.<k>`, the
  `k`th block of that name in its module, and its methods and frames after
  it (`@mw.M…`, `@mw.F…`);
- a string is named for what it says, `@mw.s.<hash>`, and a unit declares the
  ones it names and no others;
- a closure's method-table index is read from a constant the first unit
  defines, `@mw.mi…`, since the index is the method's place among every
  method of the program.

What is still numbered across the program is a **constructor's tag**, in the
order the program declares them, so a new constructor renumbers the ones after
it. And the text of a unit depends on what was inlined into it and which copies
of its generic functions the program asked for, so a change elsewhere can
change it for that reason too.

`IDYLL_SIZES=N` says, as a program is compiled, the `N` modules and the `N`
definitions that came to the most LLVM IR.

## Profile-guided builds

A build ahead of time cannot see which way a branch goes most or which calls
a program makes most; a run can. Silo keeps what a run saw with **clang's IR
profile-guided optimisation** (`crates/silo-cli/src/pgo.rs`):

```sh
silo run --train p.profdata program.cut -- ARGS   # build it counted, run it, keep a profile
silo build --profile-use p.profdata program.cut   # Guided by p.profdata
silo run --profile-use p.profdata program.cut
```

`--train` builds the program with `-fprofile-generate`, under
`target/release/native/silo/instrumented/` so that a counted object is never
taken for an ordinary one, runs it with `LLVM_PROFILE_FILE` pointing at a
directory of its own, and merges what each of its processes wrote with
`llvm-profdata merge` -- the one beside the clang that compiled it, or
`SILO_PROFDATA` -- into the file it is given. `--profile-use` compiles every
unit with `-fprofile-use=`: clang inlines what was called most, lays out
blocks by the branches taken and moves what never ran out of the way. The
profile is part of what an object and the executable are known by, so a new
one compiles them again.

Only the program's own code is counted and guided; the runtime library is
compiled once, with `silo`.

A profile names a function by a hash of its shape, so one made before an edit
still guides every function the edit did not change, and clang leaves the rest
unguided, quietly. `p.profdata.of`, beside the profile, names the program it
was made from (a hash of the IR clang compiled), and a build of another says
so: `Guided by p.profdata, a profile of an older build`.

`silo build --profile-generate` makes the counted build alone, for a run
elsewhere: on a phone, say, built with `--target`, run with
`LLVM_PROFILE_FILE` set, its `*.profraw` brought back and merged by hand.

Counting needs clang's profile runtime (`libclang_rt.profile`, in
`libclang-rt-N-dev` on Debian and Ubuntu; LLVM's Windows installer, Xcode and
the Android NDK carry it) and `llvm-profdata`. A program writes its counts
when it exits, so a run that is killed or aborts leaves none.

## Porting a module to C

The runtime is to be rewritten, a module at a time, in Idyll's low-level
fragment (`Std.Low`, extracted to C: Idyll's `docs/LOW.md`). A module moves
behind a **seam**: a C interface inside the runtime, which the rest of it
calls, defined in Rust until the C that replaces it is ready, and checked to
mean the same thing in both languages. The seam is `crates/silo/src/seam.rs`
and `crates/silo/src/seam/`.

**What C may touch.** A green thread's context and its heap are mostly Rust
types -- `Vec`s, tables, `Arc`s, coroutine stacks -- which C cannot see. What
C may read and write is split off at their head, laid out as C would:

- a context (`ctx::Ctx`, `#[repr(C)]`) begins with `spill_at` (byte 0),
  `shadow` (8) and its heap (16);
- a heap (`heap::Heap`) begins with its **core** (`heap::HeapCore`):
  `budget` (i64, byte 0 of it), `live` (isize, 8), `acquired` (u64, 16),
  `fast_free` (u64, 24) and `clean` (128 pointers, 32), 1056 bytes in all.
  These are what emitted code's allocation fast path reads at a context's
  bytes 16, 24, 32, 40 and 48 (`heap::FAST_PATH`). Everything after the core
  is the heap's **tail**, Rust's alone, with no layout anyone may assume.

`src/seam/silo_core.h` declares the two to C (`silo_ctx_head`,
`silo_heap_core`) with the block header's constants -- kinds, the uniform and
in-region bits, the region floor, a reference's descriptor. It is written by
hand, and every number in it is a `#define SILO_... N`: `build.rs` reads them
into Rust, where `crate::seam` asserts Rust's offsets, sizes and constants
equal them at every build, and the header's `_Static_assert`s hold its
structs to the same numbers wherever a C compiler reads it
(`crates/silo-cli/tests/seam.rs` has clang read it in every test run). A
change on one side the other has not made does not build.

**The functions.** The first to be ported are the block header's accessors
and the count's fast path, each `extern "C"`, named `silo_core_*`:
`is_block`, `len`, `kind`, `meta`, `first_field`, `field_desc`, `array_room`,
`share` and `erase`. `heap`'s functions of those names are these, so every
caller in the runtime goes through the seam. Their rare sides -- a share
past the region floor, the last reference erased, an erase inside a region,
a cycle candidate -- call back into Rust (`silo_core_shared_past_floor`,
`silo_core_died`, `silo_core_erased_in_region`, `silo_candidate`), and the C
reads `silo_cycles`, which the emitted module defines. One list of
signatures, in `seam.rs`, makes both the Rust definitions and the
declarations C is held to.

By default the functions are defined in Rust and the release build's
link-time optimization inlines every call, so the seam costs nothing: a
release `libsilo.a` has no call left to a `silo_core_` function, only their
exported copies. With **`--features c-header-core`** they are not defined in
Rust: `build.rs` compiles `src/seam/silo_core.c` with the system's C compiler
(the `cc` crate; C11, every warning an error, no strict aliasing, since a
block's count is the low half of its first word) and the library takes them
from it, called across the language boundary, with no inlining. That file is
a **hand-written reference implementation**, to be replaced by the C
extracted from Idyll:

```sh
cargo build --release -p silo --lib --features c-header-core
cargo test --workspace   # the corpus, on the C seam
```

The emitted code's own share, erase and allocation (`@mw.*`) are not behind
the seam: they are LLVM IR, inlined into the program, and rely on the layout
above, not on these functions. Nor are the runtime's erases with a heap in
hand -- the pending work, the collector's `let_go` -- which go with the
allocator, the next to be ported.

**To port the next module**: give what it shares with the rest a `#[repr(C)]`
head and its numbers in the header; list its functions in the `seam!` block
and declare them in the header; write their C; and hold both to the corpus,
with and without the feature, and to `SILO_LEAKS`, whose counts must not
change. The fingerprint (`fingerprint.rs`) hashes `.c` and `.h` files under
`src/` as well as `.rs`, so a program links only with a runtime built from the
C its compiler was built beside.

## Testing

- **Idyll's Cut corpus** (`crates/silo-cli/tests/corpus.rs`): every program
  of Idyll's test corpora and tutorial is built with Silo, and must print and
  answer what the reference interpreter gave. Glade is held to the same.
- **Profile-guided builds** (`crates/silo-cli/tests/pgo.rs`): a trained profile
  guides a build of the same program, which answers as it did.
- **The C seam** (`crates/silo-cli/tests/seam.rs`): clang reads
  `silo_core.h` and the reference `silo_core.c`; and the whole suite runs on a
  runtime built with `--features c-header-core` as it does on the default one
  (see "Porting a module to C").

`SILO_LEAKS` counts live blocks, for looking by hand: a program without `Ref`s,
mutable arrays or `TVar`s ends with none. It also says how many blocks were
acquired at all, which is how reuse is seen.
