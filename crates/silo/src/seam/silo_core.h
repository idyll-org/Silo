/* The seam between Silo's runtime and the parts of it written in C: the
 * layout of what both sides read and write, and the functions that are the
 * first to be ported (see docs/SILO.md, "Porting a module to C").
 *
 * Hand-written. Every `#define SILO_... <number>` below is read by
 * crates/silo/build.rs and checked against Rust's own offsets, sizes and
 * constants at every build of the runtime (crate::seam), and the
 * `_Static_assert`s at the end check the structs below against the same
 * numbers whenever a C compiler reads this file. So a change on either side
 * that the other has not made fails to build. Keep each number a plain
 * decimal or hexadecimal literal: that is all build.rs reads.
 *
 * A Silo runtime is only for 64-bit targets: a word, a pointer and a size are
 * each eight bytes.
 */

#ifndef SILO_CORE_H
#define SILO_CORE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

/* --- words ---------------------------------------------------------------
 *
 * A reference is a word: 0 is nothing, an odd word is an object with no block
 * (a nullary constructor, a closure with no captures, a small BigInt), and
 * any other word is the address of a block. */
typedef uint64_t silo_word;

/* --- a block's header -----------------------------------------------------
 *
 *   word 0   extra references: u32 (0: the only one) | length: u32
 *   word 1   kind: u8 | element descriptor: u4 | uniform: u1 | marks ... |
 *            meta: u32
 *   words    field descriptors, four bits each, sixteen to a word (absent
 *            for a uniform block, whose one descriptor is in word 1)
 *   fields
 */

/* What word 1's low byte says a block is (crate::heap). */
#define SILO_KIND_DATA 1
#define SILO_KIND_CLOSURE 2
#define SILO_KIND_STRING 3
#define SILO_KIND_ARRAY 4
#define SILO_KIND_BIGINT 5
#define SILO_KIND_CELL 6
#define SILO_KIND_RECORD 7
#define SILO_KIND_MUT_ARRAY 8
#define SILO_KIND_ONCE 9
#define SILO_KIND_COMPACT 10
#define SILO_KIND_CHANNEL 11
#define SILO_KIND_TASK 12
#define SILO_KIND_TVAR 13
#define SILO_KIND_STACK 14
#define SILO_KIND_REGION 15

/* Where word 1 keeps a uniform block's one descriptor, and the bit that says
 * a block is uniform. */
#define SILO_DESC_SHIFT 8
#define SILO_UNIFORM 0x1000
/* Word 1's bit that says a block is inside a compact region. */
#define SILO_IN_REGION 0x200000
/* A count above this may belong to a block in a region, which counts each
 * reference into it: see crate::heap::REGION_FLOOR. */
#define SILO_REGION_FLOOR 0x20000000
/* The descriptor of a field that is a reference (cut_rt::desc::REF). */
#define SILO_DESC_REF 0

/* --- the context and the heap's core ---------------------------------------
 *
 * A green thread's context (crate::ctx::Ctx) begins with these words, and
 * emitted code reads them at these offsets; what follows the heap's core is
 * Rust's alone. */

/* Size classes: blocks of fewer words than this have a clean list each. */
#define SILO_CLASSES 128

#define SILO_CTX_SPILL_AT 0
#define SILO_CTX_SHADOW 8
#define SILO_CTX_HEAP 16

#define SILO_HEAP_CORE_BUDGET 0
#define SILO_HEAP_CORE_LIVE 8
#define SILO_HEAP_CORE_ACQUIRED 16
#define SILO_HEAP_CORE_FAST_FREE 24
#define SILO_HEAP_CORE_CLEAN 32
#define SILO_HEAP_CORE_SIZE 1056

/* crate::heap::HeapCore. */
typedef struct silo_heap_core {
    /* Blocks emitted code may take from `clean` without calling in. */
    int64_t budget;
    /* Blocks acquired and not yet clean. */
    intptr_t live;
    /* Blocks acquired at all. */
    uint64_t acquired;
    /* 1 if a clean block may go straight back on its list. */
    uint64_t fast_free;
    /* Each size class's clean blocks, linked through word 1. */
    silo_word *clean[SILO_CLASSES];
} silo_heap_core;

/* The head of crate::ctx::Ctx: a context's address may be read as one. */
typedef struct silo_ctx_head {
    silo_word *spill_at;
    silo_word shadow;
    silo_heap_core heap;
} silo_ctx_head;

_Static_assert(sizeof(void *) == 8, "a Silo runtime is for 64-bit targets");
_Static_assert(offsetof(silo_ctx_head, spill_at) == SILO_CTX_SPILL_AT, "Ctx.spill_at");
_Static_assert(offsetof(silo_ctx_head, shadow) == SILO_CTX_SHADOW, "Ctx.shadow");
_Static_assert(offsetof(silo_ctx_head, heap) == SILO_CTX_HEAP, "Ctx.heap");
_Static_assert(offsetof(silo_heap_core, budget) == SILO_HEAP_CORE_BUDGET, "budget");
_Static_assert(offsetof(silo_heap_core, live) == SILO_HEAP_CORE_LIVE, "live");
_Static_assert(offsetof(silo_heap_core, acquired) == SILO_HEAP_CORE_ACQUIRED, "acquired");
_Static_assert(offsetof(silo_heap_core, fast_free) == SILO_HEAP_CORE_FAST_FREE, "fast_free");
_Static_assert(offsetof(silo_heap_core, clean) == SILO_HEAP_CORE_CLEAN, "clean");
_Static_assert(sizeof(silo_heap_core) == SILO_HEAP_CORE_SIZE, "HeapCore's size");

/* --- the functions ported first -------------------------------------------
 *
 * Defined in Rust (crate::seam) by default, and by silo_core.c under the
 * `c-header-core` feature. Every caller in the runtime goes through these.
 * `v` is a word; those that read a header want the address of a live
 * block. */

/* Is `v` the address of a block? */
bool silo_core_is_block(silo_word v);
/* The block's length: fields, elements, or a string's words. */
size_t silo_core_len(silo_word v);
/* The block's kind: one of SILO_KIND_*. */
uint64_t silo_core_kind(silo_word v);
/* The block's meta: a constructor's tag, a closure's method table, a
 * string's length in bytes. */
uint32_t silo_core_meta(silo_word v);
/* The word the block's fields start at. */
size_t silo_core_first_field(silo_word v);
/* Field `i`'s descriptor. */
int64_t silo_core_field_desc(silo_word v, size_t i);
/* The element slots an array of `n` elements is given. */
size_t silo_core_array_room(size_t n);
/* One reference more to `v`, described by `d`. */
void silo_core_share(silo_word v, int64_t d);
/* One reference fewer. */
void silo_core_erase(silo_word v, int64_t d);

/* --- what they call back into ---------------------------------------------
 *
 * The rare sides of share and erase, always Rust's (crate::seam), and what
 * the emitted module defines. */

/* A share took the count past SILO_REGION_FLOOR. */
void silo_core_shared_past_floor(silo_word v);
/* The last reference to the block at `v` is gone. */
void silo_core_died(silo_word v);
/* An erase of a block inside a region, its count already taken down. */
void silo_core_erased_in_region(silo_word v);
/* A block whose count went down without reaching zero (crate::cycles). */
void silo_candidate(silo_word v);
/* 0: no cycles; 1: found by trial deletion; 2: by tracing. The emitted
 * module defines it. */
extern const uint8_t silo_cycles;

#endif
