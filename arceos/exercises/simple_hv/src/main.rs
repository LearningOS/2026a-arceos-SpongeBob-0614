#![cfg_attr(feature = "axstd", no_std)]
#![cfg_attr(feature = "axstd", no_main)]
#![feature(asm_const)]
#![feature(riscv_ext_intrinsics)]

extern crate alloc;
#[cfg(feature = "axstd")]
extern crate axstd as std;
#[macro_use]
extern crate axlog;

mod csrs;
mod loader;
mod regs;
mod sbi;
mod task;
mod vcpu;

use alloc::boxed::Box;
use axhal::mem::{phys_to_virt, virt_to_phys, PAGE_SIZE_4K};
use axmm::AddrSpace;
use csrs::defs::hstatus;
use csrs::{RiscvCsrTrait, CSR};
use loader::load_vm_image;
use regs::GprIndex;
use riscv::register::{scause, sstatus, stval};
use sbi::SbiMessage;
use tock_registers::LocalRegisterCopy;
use vcpu::{VmCpuRegisters, _run_guest};

const VM_ENTRY: usize = 0x8020_0000;
const GUEST_HART_ID: usize = 0x1234;
const DEVICE_ADDR: usize = 64;
const DEVICE_VALUE: usize = 0x6688;

// Sv39x4 requires a four-page root table aligned to 16 KiB.
#[repr(C, align(16384))]
struct GuestPageTableRoot([u8; 4 * PAGE_SIZE_4K]);

#[cfg_attr(feature = "axstd", no_mangle)]
fn main() {
    ax_println!("Hypervisor ...");

    // A new address space for vm.
    let mut uspace = AddrSpace::new_empty(VM_ENTRY.into(), PAGE_SIZE_4K).unwrap();

    // Load vm binary file into address space.
    if let Err(e) = load_vm_image("/sbin/skernel2", &mut uspace) {
        panic!("Cannot load app! {:?}", e);
    }

    // Setup context to prepare to enter guest mode.
    let mut ctx = VmCpuRegisters::default();
    prepare_guest_context(&mut ctx);

    // All mappings for this guest fit in the first page of the Sv39x4 root.
    let mut root = Box::new(GuestPageTableRoot([0; 4 * PAGE_SIZE_4K]));
    let sv39_root = phys_to_virt(uspace.page_table_root());
    let sv39_entries = unsafe { core::slice::from_raw_parts(sv39_root.as_ptr(), PAGE_SIZE_4K) };
    root.0[..PAGE_SIZE_4K].copy_from_slice(sv39_entries);
    let root_paddr = virt_to_phys((root.0.as_ptr() as usize).into());
    write_hgatp(8usize << 60 | root_paddr.as_usize() >> 12);

    // Kick off vm and wait for it to exit.
    while !run_guest(&mut ctx, &uspace) {}

    write_hgatp(0);
}

fn write_hgatp(hgatp: usize) {
    unsafe {
        core::arch::asm!(
            "csrw hgatp, {hgatp}",
            hgatp = in(reg) hgatp,
        );
        core::arch::riscv64::hfence_gvma_all();
    }
}

fn run_guest(ctx: &mut VmCpuRegisters, uspace: &AddrSpace) -> bool {
    // A host interrupt during the switch can overwrite the guest's sepc and hstatus.
    let host_sie = CSR.sie.atomic_replace(0);
    let host_hstatus = CSR.hstatus.get_value();
    unsafe {
        _run_guest(ctx);
    }
    let cause = scause::read().cause();
    let trap_value = stval::read();
    CSR.hstatus.write_value(host_hstatus);
    CSR.sie.write_value(host_sie);
    vmexit_handler(ctx, uspace, cause, trap_value)
}

fn vmexit_handler(
    ctx: &mut VmCpuRegisters,
    uspace: &AddrSpace,
    cause: scause::Trap,
    trap_value: usize,
) -> bool {
    use scause::{Exception, Trap};

    match cause {
        Trap::Exception(Exception::VirtualSupervisorEnvCall) => {
            let sbi_msg = SbiMessage::from_regs(ctx.guest_regs.gprs.a_regs())
                .expect("Invalid guest SBI call");
            ax_println!("VmExit Reason: VSuperEcall: {:?}", sbi_msg);
            if !matches!(sbi_msg, SbiMessage::Reset(_)) {
                panic!("Unhandled guest SBI call: {:?}", sbi_msg);
            }

            let a0 = ctx.guest_regs.gprs.reg(GprIndex::A0);
            let a1 = ctx.guest_regs.gprs.reg(GprIndex::A1);
            ax_println!("a0 = {:#x}, a1 = {:#x}", a0, a1);
            assert_eq!(a0, DEVICE_VALUE);
            assert_eq!(a1, GUEST_HART_ID);
            ax_println!("Shutdown vm normally!");
            true
        }
        Trap::Exception(Exception::IllegalInstruction) => {
            let instruction = if trap_value == 0 {
                read_guest_instruction(uspace, ctx.guest_regs.sepc)
            } else {
                trap_value as u32
            };
            // `csrr rd, mhartid` encodes CSRRS with rs1=x0.
            assert_eq!(
                instruction & !(0x1f << 7),
                0xf140_2073,
                "Unsupported guest CSR read"
            );
            complete_guest_instruction(ctx, instruction, GUEST_HART_ID);
            false
        }
        Trap::Exception(Exception::LoadGuestPageFault) => {
            // The guest runs without VS-stage translation, so stval is the device address.
            assert_eq!(trap_value, DEVICE_ADDR, "Unexpected guest load address");
            let instruction = read_guest_instruction(uspace, ctx.guest_regs.sepc);
            // LD uses funct3=011 and opcode=0000011.
            assert_eq!(
                instruction & 0x707f,
                0x3003,
                "Unsupported guest device load"
            );
            complete_guest_instruction(ctx, instruction, DEVICE_VALUE);
            false
        }
        _ => {
            panic!(
                "Unhandled trap: {:?}, sepc: {:#x}, stval: {:#x}",
                cause, ctx.guest_regs.sepc, trap_value,
            );
        }
    }
}

fn read_guest_instruction(uspace: &AddrSpace, pc: usize) -> u32 {
    let mut instruction = [0; size_of::<u32>()];
    uspace
        .read(pc.into(), &mut instruction)
        .expect("Cannot read faulting guest instruction");
    u32::from_le_bytes(instruction)
}

fn complete_guest_instruction(ctx: &mut VmCpuRegisters, instruction: u32, value: usize) {
    let rd = GprIndex::from_raw((instruction >> 7) & 0x1f).unwrap();
    ctx.guest_regs.gprs.set_reg(rd, value);
    ctx.guest_regs.sepc += size_of::<u32>();
}

fn prepare_guest_context(ctx: &mut VmCpuRegisters) {
    // Set hstatus
    let mut hstatus =
        LocalRegisterCopy::<usize, hstatus::Register>::new(riscv::register::hstatus::read().bits());
    // Set Guest bit in order to return to guest mode.
    hstatus.modify(hstatus::spv::Guest);
    // Set SPVP bit in order to accessing VS-mode memory from HS-mode.
    hstatus.modify(hstatus::spvp::Supervisor);
    ctx.guest_regs.hstatus = hstatus.get();

    // Set sstatus in guest mode.
    let mut sstatus = sstatus::read();
    sstatus.set_spp(sstatus::SPP::Supervisor);
    ctx.guest_regs.sstatus = sstatus.bits();
    // Return to entry to start vm.
    ctx.guest_regs.sepc = VM_ENTRY;
}
