//! Block sorting (Burrows-Wheeler), by libsais. The only place with unsafe code and with C.

/// The last column without the end mark, and the rows of the texts that begin at every `step` (`starts`).
pub fn sort(text: &[u8]) -> (Vec<u8>, Vec<u32>) {
    let n = text.len();
    let (step, count) = crate::text::read::starts(n);
    let mut sorted = vec![0u8; n];
    let mut work = vec![0i32; n];
    let mut from = vec![0i32; count];
    // SAFETY: `text`, `sorted` and `work` hold n elements, n fits in i32 (checked by `pack`), no extra room is
    // claimed, no frequencies are asked for, and `from` has the (n - 1) / step + 1 places libsais fills.
    let r = unsafe {
        libsais_sys::libsais::libsais_bwt_aux(
            text.as_ptr(), sorted.as_mut_ptr(), work.as_mut_ptr(), n as i32, 0,
            std::ptr::null_mut(), step as i32, from.as_mut_ptr(),
        )
    };
    assert_eq!(r, 0, "libsais ran out of memory");
    (sorted, from.into_iter().map(|x| x as u32).collect())
}
