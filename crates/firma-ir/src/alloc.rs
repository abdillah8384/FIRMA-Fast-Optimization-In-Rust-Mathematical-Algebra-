//! A small-object allocator for the compiler.
//!
//! Compiling a model with 10^5 to 10^6 variables creates millions of short strings and small
//! vectors (names, index labels, expression terms). The system allocators, the Windows heap in
//! particular, spend most of the compile time on those. `FirmaAlloc` serves requests of up to
//! 512 bytes from per-thread free lists of fixed size classes (16-byte steps), carved from
//! 256 KiB chunks; larger requests go to the system allocator. Freed small blocks return to the
//! free list of the thread that frees them. Chunks are never returned to the system while the
//! process runs, which suits a compiler process and the Studio back end (memory is reused).
//!
//! Programs opt in with
//! `#[global_allocator] static GLOBAL: firma_ir::alloc::FirmaAlloc = firma_ir::alloc::FirmaAlloc;`

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::UnsafeCell;
use std::ptr::null_mut;

const STEP: usize = 16;
const MAX_SMALL: usize = 512;
const CLASSES: usize = MAX_SMALL / STEP;
const CHUNK: usize = 256 * 1024;

struct Local {
    free: [*mut u8; CLASSES],
    bump: *mut u8,
    end: *mut u8,
}

thread_local! {
    static LOCAL: UnsafeCell<Local> = const {
        UnsafeCell::new(Local { free: [null_mut(); CLASSES], bump: null_mut(), end: null_mut() })
    };
}

pub struct FirmaAlloc;

#[inline]
fn class_of(layout: &Layout) -> Option<usize> {
    if layout.size() <= MAX_SMALL && layout.align() <= STEP {
        Some((layout.size().max(1) + STEP - 1) / STEP - 1)
    } else {
        None
    }
}

unsafe impl GlobalAlloc for FirmaAlloc {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let Some(c) = class_of(&layout) else { return System.alloc(layout) };
        let r = LOCAL.try_with(|l| {
            let l = &mut *l.get();
            let head = l.free[c];
            if !head.is_null() {
                l.free[c] = *(head as *mut *mut u8);
                return head;
            }
            let size = (c + 1) * STEP;
            if (l.end as usize) - (l.bump as usize) < size || l.bump.is_null() {
                let chunk = System.alloc(Layout::from_size_align_unchecked(CHUNK, STEP));
                if chunk.is_null() {
                    return null_mut();
                }
                l.bump = chunk;
                l.end = chunk.add(CHUNK);
            }
            let p = l.bump;
            l.bump = p.add(size);
            p
        });
        match r {
            Ok(p) => p,
            // thread-local storage already torn down (thread exit): fall back to the system,
            // with the block padded so a later small-class free cannot be confused with it
            Err(_) => System.alloc(Layout::from_size_align_unchecked(MAX_SMALL + STEP, STEP)),
        }
    }

    #[inline]
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        let Some(c) = class_of(&layout) else { return System.dealloc(ptr, layout) };
        // A small block is never handed back to the system: if the thread is exiting it leaks.
        let _ = LOCAL.try_with(|l| {
            let l = &mut *l.get();
            *(ptr as *mut *mut u8) = l.free[c];
            l.free[c] = ptr;
        });
    }

    #[inline]
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let new_layout = Layout::from_size_align_unchecked(new_size, layout.align());
        match (class_of(&layout), class_of(&new_layout)) {
            (None, None) => System.realloc(ptr, layout, new_size),
            (Some(a), Some(b)) if a == b => ptr,
            _ => {
                let p = self.alloc(new_layout);
                if !p.is_null() {
                    std::ptr::copy_nonoverlapping(ptr, p, layout.size().min(new_size));
                    self.dealloc(ptr, layout);
                }
                p
            }
        }
    }
}
