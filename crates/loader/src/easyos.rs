//! P4.7 easyos backend: the reusable, `no_std` `Host` implementation for the
//! easyos microkernel (seL4-style) ring-3 `windinserver`.
//!
//! The easyos loader maps each PE into a fresh guest VSpace.  Frames are
//! retyped from the boot Untyped and **dual-mapped**:
//!   * into the server's own VSpace at a scratch address (so the loader can
//!     write section bytes / relocations / IAT slots through `Host::writable`),
//!   * into the guest VSpace at the PE's `ImageBase` (so the guest executes it).
//!
//! The kernel calls live behind the [`EasySpace`] trait so that
//!   * the ring-3 `windinserver` supplies an adapter over `easyrt`
//!     (`untyped_retype` + `frame_map` into `SELF_VSPACE` / the guest VSpace),
//!   * host-side gates can supply a simulator that enforces the same dual
//!     mapping semantics (guest page != scratch page) without a kernel.
//!
//! Everything here is `no_std` + `alloc`; it builds with or without the `std`
//! feature.

use alloc::vec::Vec;

/// Kernel object operations the easyos loader needs.
pub trait EasySpace {
    /// Retype one 4 KiB frame from the untyped pool; returns a frame id.
    fn alloc_frame(&mut self) -> Option<u64>;
    /// Map frame `frame` into the server's own VSpace at `va` (scratch view).
    fn map_scratch(&mut self, frame: u64, va: u64) -> bool;
    /// Map frame `frame` into the guest VSpace `vs` at `va`.
    fn map_guest(&mut self, frame: u64, vs: u64, va: u64) -> bool;
}

/// `Host` implementation over an [`EasySpace`]: maps guest images with
/// dual-mapped frames, records page protections, and resolves imports through
/// the supplied callbacks.
pub struct EasyHost<S: EasySpace> {
    pub space: S,
    /// Guest VSpace capability (slot id on easyos).
    pub vs: u64,
    /// Next frame slot to allocate.
    pub next_slot: u64,
    /// Next scratch virtual address in the server's VSpace.
    pub next_scratch: u64,
    /// (guest page, scratch page) pairs for `writable` translation.
    pub maps: Vec<(u64, u64)>,
    /// Import resolver: (dll_lower, name, ordinal, by_ordinal) -> address.
    pub resolve_fn: fn(&str, Option<&str>, u16, bool) -> Option<u64>,
    /// Fallback for unresolved imports.
    pub missing_fn: fn(&str, Option<&str>, u16, bool) -> u64,
    /// Page-protection requests recorded by `protect` (addr, len, prot).
    pub protected: Vec<(u64, u64, i32)>,
}

impl<S: EasySpace> EasyHost<S> {
    pub fn new(space: S, vs: u64, next_slot: u64, next_scratch: u64,
               resolve_fn: fn(&str, Option<&str>, u16, bool) -> Option<u64>,
               missing_fn: fn(&str, Option<&str>, u16, bool) -> u64) -> Self {
        EasyHost { space, vs, next_slot, next_scratch, maps: Vec::new(), resolve_fn, missing_fn, protected: Vec::new() }
    }
}

impl<S: EasySpace> crate::Host for EasyHost<S> {
    fn alloc(&mut self, preferred: u64, len: usize) -> Option<u64> {
        if preferred == 0 || len == 0 { return None; }
        let pages = (len + 4095) / 4096;
        let base = preferred & !0xfff;
        for i in 0..pages as u64 {
            let slot = self.next_slot;
            self.next_slot += 1;
            let frame = self.space.alloc_frame()?;
            let scratch = self.next_scratch;
            self.next_scratch += 4096;
            if !self.space.map_scratch(frame, scratch) { return None; }
            unsafe { core::ptr::write_bytes(scratch as *mut u8, 0, 4096); }
            if !self.space.map_guest(frame, self.vs, base + i * 4096) { return None; }
            self.maps.push((base + i * 4096, scratch));
            let _ = slot;
        }
        Some(base)
    }
    fn writable(&mut self, addr: u64) -> *mut u8 {
        let page = addr & !0xfff;
        for &(g, s) in self.maps.iter() {
            if g == page { return (s + (addr & 0xfff)) as *mut u8; }
        }
        core::ptr::null_mut()
    }
    fn protect(&mut self, addr: u64, len: usize, prot: i32) {
        self.protected.push((addr, len as u64, prot));
    }
    fn resolve(&mut self, dll: &str, name: Option<&str>, ordinal: u16, by_ordinal: bool) -> Option<u64> {
        (self.resolve_fn)(dll, name, ordinal, by_ordinal)
    }
    fn missing(&mut self, dll: &str, name: Option<&str>, ordinal: u16, by_ordinal: bool) -> u64 {
        (self.missing_fn)(dll, name, ordinal, by_ordinal)
    }
}
