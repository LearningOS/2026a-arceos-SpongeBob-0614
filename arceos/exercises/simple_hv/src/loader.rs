use crate::VM_ENTRY;
use axhal::mem::PAGE_SIZE_4K;
use axhal::paging::MappingFlags;
use axmm::AddrSpace;
use std::fs::File;
use std::io::{self, Read};

pub fn load_vm_image(fname: &str, uspace: &mut AddrSpace) -> io::Result<()> {
    ax_println!("app: {}", fname);
    let mut file = File::open(fname)?;
    let len = file.metadata()?.len();
    if len == 0 || len > PAGE_SIZE_4K as u64 {
        return Err(io::Error::InvalidData);
    }
    let mut buf = [0; PAGE_SIZE_4K];
    let image = &mut buf[..len as usize];
    file.read_exact(image)?;

    uspace.map_alloc(
        VM_ENTRY.into(),
        PAGE_SIZE_4K,
        MappingFlags::READ | MappingFlags::WRITE | MappingFlags::EXECUTE | MappingFlags::USER,
        true,
    )?;
    uspace.write(VM_ENTRY.into(), image)
}
