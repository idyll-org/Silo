//! **The seam** between this runtime and the parts of it that are C: the
//! layout both sides share, and the first functions to be ported, behind a C
//! interface (`docs/SILO.md`, "Porting a module to C").
//!
//! `src/seam/silo_core.h` says it all for C. `build.rs` reads its numbers
//! into `SEAM_LAYOUT` (below), and the assertions here hold Rust's offsets,
//! sizes and constants to them at every build, so the header cannot drift
//! from the Rust without the build saying so; the header's own
//! `_Static_assert`s hold its structs to the same numbers wherever a C
//! compiler reads it.
//!
//! The functions are `extern "C"`, and every caller in the runtime goes
//! through them -- `crate::heap`'s `is_block`, `len`, `share` and the rest are
//! these. By default they are defined here, in Rust, and link-time
//! optimization inlines them where they are called, as before there was a
//! seam. Under the `c-header-core` feature they are not: they are declared,
//! and taken from `src/seam/silo_core.c`, which `build.rs` compiles -- a
//! hand-written reference implementation for now, C extracted from Idyll
//! later. What they call back into -- the rare sides of a share and an
//! erase -- is Rust's either way, and defined here too.

use crate::heap::{self, Word};

/// What `src/seam/silo_core.h` defines, as `build.rs` read it.
#[allow(dead_code)]
mod layout {
    include!(concat!(env!("OUT_DIR"), "/seam_layout.rs"));
}

/// Both sides' functions from one list of signatures, so the declarations C
/// is held to and the definitions Rust has cannot disagree.
macro_rules! seam {
    ($(
        $(#[$doc:meta])*
        fn $name:ident($($arg:ident: $ty:ty),*) $(-> $ret:ty)? $body:block
    )*) => {
        #[cfg(not(feature = "c-header-core"))]
        mod rust {
            #[allow(unused_imports)]
            use super::*;
            $(
                $(#[$doc])*
                ///
                /// # Safety
                ///
                /// A word that is a block must be a live block's address.
                #[unsafe(no_mangle)]
                pub unsafe extern "C" fn $name($($arg: $ty),*) $(-> $ret)? $body
            )*
        }
        #[cfg(not(feature = "c-header-core"))]
        pub use rust::*;

        #[cfg(feature = "c-header-core")]
        unsafe extern "C" {
            $(
                $(#[$doc])*
                pub fn $name($($arg: $ty),*) $(-> $ret)?;
            )*
        }
    };
}

seam! {
    /// Is `v` the address of a block?
    fn silo_core_is_block(v: Word) -> bool {
        v != 0 && v & 1 == 0
    }

    /// The block's length: its fields, its elements, a string's words.
    fn silo_core_len(v: Word) -> usize {
        (heap::word(v, 0) >> 32) as usize
    }

    /// The block's kind: `crate::heap::DATA` and the rest.
    fn silo_core_kind(v: Word) -> u64 {
        heap::word(v, 1) & 0xFF
    }

    /// The block's meta: a constructor's tag, a closure's method table, a
    /// string's length in bytes.
    fn silo_core_meta(v: Word) -> u32 {
        (heap::word(v, 1) >> 32) as u32
    }

    /// The word the block's fields start at.
    fn silo_core_first_field(v: Word) -> usize {
        if heap::word(v, 1) & heap::UNIFORM != 0 {
            2
        } else {
            2 + unsafe { silo_core_len(v) }.div_ceil(16)
        }
    }

    /// Field `i`'s descriptor.
    fn silo_core_field_desc(v: Word, i: usize) -> i64 {
        if heap::word(v, 1) & heap::UNIFORM != 0 {
            ((heap::word(v, 1) >> heap::DESC_SHIFT) & 15) as i64
        } else {
            ((heap::word(v, 2 + i / 16) >> (4 * (i % 16))) & 15) as i64
        }
    }

    /// The element slots an array of `n` elements is given: see
    /// [`heap::array_room`].
    fn silo_core_array_room(n: usize) -> usize {
        if n <= 8 {
            return n;
        }
        let p = n.next_power_of_two();
        let q = p / 4 * 3;
        if q >= n { q } else { p }
    }

    /// One reference more to `v`, described by `d`.
    fn silo_core_share(v: Word, d: i64) {
        if d == cut_rt::desc::REF && unsafe { silo_core_is_block(v) } {
            // Safety: a live block's count.
            let rc = unsafe { &mut *(v as *mut u32) };
            *rc += 1;
            if *rc > heap::REGION_FLOOR {
                heap::shared_past_floor(v);
            }
        }
    }

    /// One reference fewer.
    fn silo_core_erase(v: Word, d: i64) {
        if d == cut_rt::desc::REF && unsafe { silo_core_is_block(v) } {
            // Safety: a live block's count.
            let rc = unsafe { &mut *(v as *mut u32) };
            if *rc == 0 {
                heap::died(v);
            } else {
                let region = heap::erased_in_region(v, *rc);
                *rc -= 1;
                if region {
                    // Safety: its own bit says it is in a region. The region
                    // cannot go under us: this is one of its own references.
                    unsafe { crate::region::erased(v) };
                } else if crate::cycles::trial() {
                    crate::cycles::silo_candidate(v);
                }
            }
        }
    }
}

// --- what the functions call back into --------------------------------------
//
// Rust's always: the rare sides of a share and an erase, which reach into the
// heap's tail, regions and the cycle collector.

/// A share has taken the count of the block at `v` past
/// [`heap::REGION_FLOOR`]: see [`heap::shared_past_floor`].
#[unsafe(no_mangle)]
pub extern "C" fn silo_core_shared_past_floor(v: Word) {
    heap::shared_past_floor(v);
}

/// The last reference to the block at `v` is gone.
#[unsafe(no_mangle)]
pub extern "C" fn silo_core_died(v: Word) {
    heap::died(v);
}

/// An erase of the block at `v`, inside a region, has taken its count down.
///
/// # Safety
///
/// `v` must be a block inside a region.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn silo_core_erased_in_region(v: Word) {
    // Safety: the caller's word.
    unsafe { crate::region::erased(v) };
}

// --- the layout, checked ------------------------------------------------------

const _: () = {
    use crate::ctx::Ctx;
    use crate::heap::{Heap, HeapCore};
    use layout::*;
    use std::mem::{offset_of, size_of};

    assert!(size_of::<usize>() == 8 && size_of::<*const ()>() == 8);

    assert!(offset_of!(Ctx, spill_at) == SILO_CTX_SPILL_AT as usize);
    assert!(offset_of!(Ctx, shadow) == SILO_CTX_SHADOW as usize);
    assert!(offset_of!(Ctx, heap) + offset_of!(Heap, core) == SILO_CTX_HEAP as usize);
    assert!(offset_of!(HeapCore, budget) == SILO_HEAP_CORE_BUDGET as usize);
    assert!(offset_of!(HeapCore, live) == SILO_HEAP_CORE_LIVE as usize);
    assert!(offset_of!(HeapCore, acquired) == SILO_HEAP_CORE_ACQUIRED as usize);
    assert!(offset_of!(HeapCore, fast_free) == SILO_HEAP_CORE_FAST_FREE as usize);
    assert!(offset_of!(HeapCore, clean) == SILO_HEAP_CORE_CLEAN as usize);
    assert!(size_of::<HeapCore>() == SILO_HEAP_CORE_SIZE as usize);
    assert!(heap::CLASSES == SILO_CLASSES as usize);

    assert!(heap::DATA == SILO_KIND_DATA);
    assert!(heap::CLOSURE == SILO_KIND_CLOSURE);
    assert!(heap::STRING == SILO_KIND_STRING);
    assert!(heap::ARRAY == SILO_KIND_ARRAY);
    assert!(heap::BIGINT == SILO_KIND_BIGINT);
    assert!(heap::CELL == SILO_KIND_CELL);
    assert!(heap::RECORD == SILO_KIND_RECORD);
    assert!(heap::MUT_ARRAY == SILO_KIND_MUT_ARRAY);
    assert!(heap::ONCE == SILO_KIND_ONCE);
    assert!(heap::COMPACT == SILO_KIND_COMPACT);
    assert!(heap::CHANNEL == SILO_KIND_CHANNEL);
    assert!(heap::TASK == SILO_KIND_TASK);
    assert!(heap::TVAR == SILO_KIND_TVAR);
    assert!(heap::STACK == SILO_KIND_STACK);
    assert!(heap::REGION == SILO_KIND_REGION);

    assert!(heap::DESC_SHIFT as u64 == SILO_DESC_SHIFT);
    assert!(heap::UNIFORM == SILO_UNIFORM);
    assert!(heap::IN_REGION == SILO_IN_REGION);
    assert!(heap::REGION_FLOOR as u64 == SILO_REGION_FLOOR);
    assert!(cut_rt::desc::REF as u64 == SILO_DESC_REF);
};
