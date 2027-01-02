/* A hand-written C reference implementation of the functions silo_core.h
 * declares, linked in place of Rust's (crate::seam) under the
 * `c-header-core` feature. It is to be replaced by C extracted from Idyll's
 * low-level fragment; until then it is what shows the seam holds -- the
 * corpus runs the same on it as on Rust's.
 *
 * Built by crates/silo/build.rs, without strict aliasing: a block's count is
 * read as the low half of its first word, as the Rust does.
 */

#include "silo_core.h"

static inline silo_word word(silo_word v, size_t i) {
    return ((const silo_word *)(uintptr_t)v)[i];
}

static inline uint32_t *count(silo_word v) {
    /* The low 32 bits of word 0, on a little-endian target. */
    return (uint32_t *)(uintptr_t)v;
}

static inline bool uniform(silo_word v) {
    return (word(v, 1) & SILO_UNIFORM) != 0;
}

bool silo_core_is_block(silo_word v) {
    return v != 0 && (v & 1) == 0;
}

size_t silo_core_len(silo_word v) {
    return (size_t)(word(v, 0) >> 32);
}

uint64_t silo_core_kind(silo_word v) {
    return word(v, 1) & 0xFF;
}

uint32_t silo_core_meta(silo_word v) {
    return (uint32_t)(word(v, 1) >> 32);
}

size_t silo_core_first_field(silo_word v) {
    if (uniform(v)) {
        return 2;
    }
    return 2 + (silo_core_len(v) + 15) / 16;
}

int64_t silo_core_field_desc(silo_word v, size_t i) {
    if (uniform(v)) {
        return (int64_t)((word(v, 1) >> SILO_DESC_SHIFT) & 15);
    }
    return (int64_t)((word(v, 2 + i / 16) >> (4 * (i % 16))) & 15);
}

size_t silo_core_array_room(size_t n) {
    if (n <= 8) {
        return n;
    }
    /* The next power of two at or above n, and three quarters of it. */
    size_t p = 16;
    while (p < n) {
        p <<= 1;
    }
    size_t q = p / 4 * 3;
    return q >= n ? q : p;
}

void silo_core_share(silo_word v, int64_t d) {
    if (d == SILO_DESC_REF && silo_core_is_block(v)) {
        uint32_t *rc = count(v);
        *rc += 1;
        if (*rc > SILO_REGION_FLOOR) {
            silo_core_shared_past_floor(v);
        }
    }
}

void silo_core_erase(silo_word v, int64_t d) {
    if (d == SILO_DESC_REF && silo_core_is_block(v)) {
        uint32_t *rc = count(v);
        if (*rc == 0) {
            silo_core_died(v);
            return;
        }
        bool region = *rc > SILO_REGION_FLOOR && (word(v, 1) & SILO_IN_REGION) != 0;
        *rc -= 1;
        if (region) {
            silo_core_erased_in_region(v);
        } else if (silo_cycles == 1) {
            silo_candidate(v);
        }
    }
}
