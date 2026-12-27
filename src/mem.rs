//! Memory for large buffers: 2 MiB pages where the system offers them (hundreds of times fewer page faults), and returned
//! to the system as soon as it is freed, so that `--memory` holds. Everything else goes to the normal allocator.
//! The program sets it (`main.rs`), not the library: who uses the library keeps the choice.
use std::{alloc::{GlobalAlloc, Layout, System}, ffi::c_void, ptr, sync::atomic::{AtomicBool, Ordering::Relaxed}};

const LARGE: usize = 1 << 20;
const HUGE: usize = 2 << 20;
pub struct Alloc;
/// Set for packing, which fills most of its buffers again and again: those that it hardly fills are named with `sparse`. Reading touches little of them, and clearing 2 MiB pages costs more than it saves.
pub static HUGE_PAGES: AtomicBool = AtomicBool::new(false);

fn round(n: usize) -> usize { n.div_ceil(HUGE) * HUGE }
unsafe fn map(n: usize) -> *mut u8 {
    // a large page that the buffer covers only in part would be taken whole
    let whole = n / HUGE * HUGE;
    // map a little more to find an aligned stretch, and give the ends back
    let n = round(n); let Some(more) = n.checked_add(HUGE) else { return ptr::null_mut() };
    let p = libc::mmap(ptr::null_mut(), more, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE, -1, 0);
    if p == libc::MAP_FAILED { return ptr::null_mut() }
    let start = round(p as usize); let head = start - p as usize;
    if head > 0 { libc::munmap(p, head); }
    if HUGE - head > 0 { libc::munmap((start + n) as *mut c_void, HUGE - head); }
    if whole > 0 && HUGE_PAGES.load(Relaxed) { libc::madvise(start as *mut c_void, whole, libc::MADV_HUGEPAGE); }
    start as *mut u8
}
/// A new, empty list with room for the worst case, of which mostly only the beginning is used: small pages, so that it takes no more memory than it holds.
pub fn sparse<T>(v: &mut Vec<T>) {
    let n = v.capacity() * std::mem::size_of::<T>();
    // SAFETY: a buffer of this size is a mapping of its own (`map`); this changes only how the system fills it. With another allocator the system refuses the address, or takes the hint for a neighbour too: no byte changes either way
    if n >= LARGE { unsafe { libc::madvise(v.as_mut_ptr() as *mut c_void, round(n), libc::MADV_NOHUGEPAGE); } }
}
/// `n` bytes, rounded up to large pages if they fill most of the last one.
pub fn whole(n: usize) -> usize { if n % HUGE > HUGE / 4 { round(n) } else { n } }
/// The opposite, for a list that is about to be filled to its end: large pages, as far as it fills them. Reading a block writes every byte of these buffers once,
/// and mapping them page by page takes longer than some steps.
pub fn dense<T>(v: &mut Vec<T>) {
    let n = v.capacity() * std::mem::size_of::<T>() / HUGE * HUGE;
    // SAFETY: as for `sparse`
    if n > 0 { unsafe { libc::madvise(v.as_mut_ptr() as *mut c_void, n, libc::MADV_HUGEPAGE); } }
}
unsafe impl GlobalAlloc for Alloc {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 { if l.size() >= LARGE { map(l.size()) } else { System.alloc(l) } }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 { if l.size() >= LARGE { map(l.size()) } else { System.alloc_zeroed(l) } }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) { if l.size() >= LARGE { libc::munmap(p as *mut c_void, round(l.size())); } else { System.dealloc(p, l) } }
}

/// For C libraries that take allocation functions: the size is kept in front of the memory.
pub unsafe extern "C" fn c_alloc(_: *mut c_void, n: usize) -> *mut c_void {
    let l = Layout::from_size_align_unchecked(n + 64, 64); let p = Alloc.alloc(l);
    if p.is_null() { return ptr::null_mut() }
    (p as *mut usize).write(n + 64); p.add(64) as *mut c_void
}
pub unsafe extern "C" fn c_free(_: *mut c_void, p: *mut c_void) {
    if p.is_null() { return }
    let p = (p as *mut u8).sub(64); let n = (p as *mut usize).read(); Alloc.dealloc(p, Layout::from_size_align_unchecked(n, 64));
}
