cfg_if::cfg_if! {
    if #[cfg(feature = "myfs")] {
        pub mod myfs;
    } else if #[cfg(feature = "fatfs")] {
        pub mod fatfs;
    }
}

#[cfg(feature = "devfs")]
pub use axfs_devfs as devfs;

#[cfg(any(feature = "ramfs", feature = "procfs", feature = "sysfs"))]
use axsync::spin::SpinNoIrq as RamFsLock;

// Use the in-tree implementation for the mounted RAM filesystems.
#[cfg(any(feature = "ramfs", feature = "procfs", feature = "sysfs"))]
#[path = "../../../../axfs_ramfs/src/ramfs.rs"]
pub mod ramfs;
