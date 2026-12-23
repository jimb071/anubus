//! The host GPU's setup, shared by everything that draws on it: one
//! `wgpu::Instance` for the process, and one lock around creating
//! instances, choosing adapters and opening devices.
//!
//! Each rasteriser (the Voodoo2's, the VSA-100's, the Radeon's) used to make
//! its own instance and drop it with its device. On a Linux desktop the
//! Vulkan loader loads the implicit layers (Steam's overlay and Fossilize,
//! MangoHud, gamescope's WSI) into every instance and unloads them when it
//! is destroyed. With tests making and dropping rasterisers on many threads
//! at once, a test program died with SIGSEGV twice in
//! `vkEnumerateInstanceExtensionProperties`: a call through a null pointer
//! inside the loader (docs/testing.md, "Found by the Linux run"). The one
//! instance here is made once and never destroyed while the process runs,
//! and the setup calls into the loader and the driver take turns.
//!
//! The lock is held only while a device is set up, never while drawing. The
//! app sets up its GPU once, so the lock costs it one uncontended
//! acquisition.

use std::sync::{Mutex, OnceLock, PoisonError};

static SETUP: Mutex<()> = Mutex::new(());
static INSTANCE: OnceLock<wgpu::Instance> = OnceLock::new();

/// Run `f` with the setup lock held: for code that makes its own instance
/// (a window's renderer, which picks its backends and needs a surface).
pub fn serialized<T>(f: impl FnOnce() -> T) -> T {
    // A panic in another setup leaves nothing half-made that this one
    // would see: carry on.
    let _turn = SETUP.lock().unwrap_or_else(PoisonError::into_inner);
    f()
}

/// Run `f` with the setup lock held and the process's shared instance
/// (made with the default descriptor on first use): for choosing an
/// adapter and opening a device on it.
pub fn with_instance<T>(f: impl FnOnce(&wgpu::Instance) -> T) -> T {
    serialized(|| f(INSTANCE.get_or_init(|| wgpu::Instance::new(&Default::default()))))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Many threads at once get the same instance, and a panic inside the
    /// lock does not stop the next setup.
    #[test]
    fn threads_share_one_instance_and_a_panic_does_not_block_the_next() {
        let addrs: Vec<usize> = (0..8)
            .map(|_| std::thread::spawn(|| with_instance(|i| i as *const _ as usize)))
            .collect::<Vec<_>>()
            .into_iter()
            .map(|t| t.join().unwrap())
            .collect();
        assert!(addrs.windows(2).all(|w| w[0] == w[1]));
        let _ = std::thread::spawn(|| serialized(|| panic!("a failed setup"))).join();
        assert_eq!(serialized(|| 7), 7);
    }
}
