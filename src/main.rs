use std::{fs::OpenOptions, os::fd::AsRawFd};

fn main() {
    println!("the start of the hang");

    // use ioctl to interact with the kvm device
    // open /dev/kvm to an fd
    // ioctl sends numbered request to the above fd.

    let kvm = OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/kvm")
        .expect("open /dev/kvm");

    let version = api_version(kvm.as_raw_fd());
    println!("KVM version: {version}");

    let vm_fd = create_vm(kvm.as_raw_fd());
    // Expect it to be 4.
    println!("vm fd: {vm_fd}");

    // Allocate some memory to vm.
    let result = allocate_memory(vm_fd);
    println!("Initial memory allocation succeeded. RC:{result}");
    //Allocate some cpu
    let vcpu_fd = allocate_cpu(vm_fd);

    println!("CPU allocation succeeded: RC: {vcpu_fd}");

    let run = report_cpu(kvm.as_raw_fd(), vcpu_fd);

    aim_cpu(vcpu_fd);
    // run the vcpu.
    // let rc = unsafe { libc::ioctl(vcpu_fd, (0xAEu64 << 8) | 0x80, 0) };
    // if rc < 0 {
    //     panic!("run: {}", std::io::Error::last_os_error());
    // }
    // let reason = unsafe { (*run).exit_reason };
    // println!("exit_reason {reason}");

    loop {
        let rc = unsafe { libc::ioctl(vcpu_fd, (0xAEu64 << 8) | 0x80, 0) };
        if rc < 0 {
            panic!("run: {}", std::io::Error::last_os_error());
        }
        let reason = unsafe { (*run).exit_reason };
        if reason == 2 {
            let offset = unsafe { (*run).io_data_offset } as usize;
            let byte = unsafe { *(run as *const u8).add(offset) };
            let port = unsafe { (*run).io_port };
            println!("port {port:#x} | {port} sent {byte:#x}");
        } else if reason == 5 {
            println!("hlt");
            break;
        } else {
            println!("exit_reason {reason}");
            break;
        }
    }
}

fn api_version(kvm_dd: i32) -> i32 {
    const KVM_GET_API_VERSION: libc::c_ulong = 0xAEu64 << 8;

    // ioctl is a C function. Rust does not check its arguments,
    // so the call sits in an unsafe block.
    let rc = unsafe { libc::ioctl(kvm_dd, KVM_GET_API_VERSION, 0) };

    if rc < 0 {
        panic!("{}", std::io::Error::last_os_error())
    }
    rc
}
// Create an empty virtual machine.
// Returns a fd to the machine.
fn create_vm(kvm_dd: i32) -> i32 {
    const KVM_CREATE_VM: libc::c_ulong = (0xAEu64 << 8) | 1;

    let rc = unsafe { libc::ioctl(kvm_dd, KVM_CREATE_VM, 0) };

    if rc < 0 {
        panic!("{}", std::io::Error::last_os_error())
    }
    rc
}
// keeps fields in same order and size as the C struct in the header.
// allocate the page with mmap and not Vec or such, so the address is page-aligned and will not
// move.
// leave that mapping allocated for the rest of program; the kernel program will use those bytes
// as guest ram.
#[repr(C)]
struct KvmUserspaceMemoryRegion {
    slot: u32,
    flags: u32,
    guest_phys_addr: u64,
    memory_size: u64,
    userspace_addr: u64,
}
fn allocate_memory(vm_fd: i32) -> i32 {
    // 1 << 30 -> write direction
    // 32 is struct size
    // 0xAE is kvm ofcause
    // 0x46 is this command
    const KVM_SET_USER_MEMORY_REGION: libc::c_ulong =
        (1u64 << 30) | (32 << 16) | (0xAE << 8) | 0x46;

    let mem = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            0x1000,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
            -1,
            0,
        )
    };

    if mem == libc::MAP_FAILED {
        panic!("mmap: {}", std::io::Error::last_os_error())
    }

    let region = KvmUserspaceMemoryRegion {
        slot: 0,             // first memory slot
        flags: 0,            //ordinary read/write RAM
        guest_phys_addr: 0,  // appears at guest address 0
        memory_size: 0x1000, //one page
        userspace_addr: mem as u64,
    };

    let rc = unsafe {
        libc::ioctl(
            vm_fd,
            KVM_SET_USER_MEMORY_REGION,
            &region as *const KvmUserspaceMemoryRegion,
        )
    };

    if rc < 0 {
        panic!("{}", std::io::Error::last_os_error())
    }

    // halt
    // unsafe { *(mem as *mut u8) = 0xf4 }

    // right some code.
    // right a byte in the vmm serial port. then halt.
    let code: [u8; 7] = [0xba, 0xf8, 0x03, 0xb0, b'A', 0xee, 0xf4];
    unsafe {
        std::ptr::copy_nonoverlapping(code.as_ptr(), mem as *mut u8, code.len());
    }
    rc
}

fn allocate_cpu(vm_fd: i32) -> i32 {
    const KVM_CREATE_VCPU: libc::c_ulong = (0xAEu64 << 8) | 0x41;

    let rc = unsafe { libc::ioctl(vm_fd, KVM_CREATE_VCPU, 0) };

    if rc < 0 {
        panic!("{}", std::io::Error::last_os_error())
    }

    rc
}
#[repr(C)]
struct KvmRun {
    request_interrupt_window: u8,
    immediate_exit: u8,
    padding1: [u8; 6],
    exit_reason: u32,
    ready_for_interrupt_injection: u8,
    if_flag: u8,
    flags: u16,
    cr8: u64,
    apic_base: u64,
    io_direction: u8,
    io_size: u8,
    io_port: u16,
    io_count: u32,
    io_data_offset: u64,
}
fn report_cpu(kvm_dd: i32, vcpu_fd: i32) -> *mut KvmRun {
    // a shared mailbox*/swapfile that the host kernel rights to when it recovers the cpu.

    const KVM_GET_VCPU_MAP_SIZE: libc::c_ulong = (0xAEu64 << 8) | 0x04;

    let size = unsafe { libc::ioctl(kvm_dd, KVM_GET_VCPU_MAP_SIZE, 0) };

    if size < 0 {
        panic!("{}", std::io::Error::last_os_error())
    }

    let run = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            size as usize,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_SHARED,
            vcpu_fd,
            0,
        )
    };

    if run == libc::MAP_FAILED {
        panic!("mmap run: {}", std::io::Error::last_os_error())
    }
    run as *mut KvmRun
}

#[repr(C)]
struct KvmSegment {
    base: u64,
    limit: u32,
    selector: u16,
    type_: u8,
    present: u8,
    dpl: u8,
    db: u8,
    s: u8,
    l: u8,
    g: u8,
    avl: u8,
    unusable: u8,
    padding: u8,
}

#[repr(C)]
struct KvmDtable {
    base: u64,
    limit: u16,
    padding: [u16; 3],
}

#[repr(C)]
struct KvmSregs {
    cs: KvmSegment,
    ds: KvmSegment,
    es: KvmSegment,
    fs: KvmSegment,
    gs: KvmSegment,
    ss: KvmSegment,
    tr: KvmSegment,
    ldt: KvmSegment,
    gdt: KvmDtable,
    idt: KvmDtable,
    cr0: u64,
    cr2: u64,
    cr3: u64,
    cr4: u64,
    cr8: u64,
    efer: u64,
    apic_base: u64,
    interrupt_bitmap: [u64; 4],
}

#[repr(C)]
struct KvmRegs {
    rax: u64,
    rbx: u64,
    rcx: u64,
    rdx: u64,
    rsi: u64,
    rdi: u64,
    rsp: u64,
    rbp: u64,
    r8: u64,
    r9: u64,
    r10: u64,
    r11: u64,
    r12: u64,
    r13: u64,
    r14: u64,
    r15: u64,
    rip: u64,
    rflags: u64,
}

// aims the cpu to the start of the allocated memory page instead of the hardward clock reset point
fn aim_cpu(vcpu_fd: i32) {
    let get_sregs: libc::c_ulong =
        (2u64 << 30) | ((size_of::<KvmSregs>() as u64) << 16) | (0xAE << 8) | 0x83;
    let set_sregs: libc::c_ulong =
        (1u64 << 30) | ((size_of::<KvmSregs>() as u64) << 16) | (0xAE << 8) | 0x84;

    let mut sregs = unsafe { std::mem::zeroed::<KvmSregs>() };
    let rc = unsafe { libc::ioctl(vcpu_fd, get_sregs, &mut sregs) };
    if rc < 0 {
        panic!("get sregs: {}", std::io::Error::last_os_error());
    }
    sregs.cs.base = 0;
    sregs.cs.selector = 0;
    let rc = unsafe { libc::ioctl(vcpu_fd, set_sregs, &sregs) };
    if rc < 0 {
        panic!("set sregs: {}", std::io::Error::last_os_error());
    }

    let get_regs: libc::c_ulong =
        (2u64 << 30) | ((size_of::<KvmRegs>() as u64) << 16) | (0xAE << 8) | 0x81;
    let set_regs: libc::c_ulong =
        (1u64 << 30) | ((size_of::<KvmRegs>() as u64) << 16) | (0xAE << 8) | 0x82;

    let mut regs = unsafe { std::mem::zeroed::<KvmRegs>() };
    let rc = unsafe { libc::ioctl(vcpu_fd, get_regs, &mut regs) };
    if rc < 0 {
        panic!("get regs: {}", std::io::Error::last_os_error());
    }
    regs.rip = 0;
    let rc = unsafe { libc::ioctl(vcpu_fd, set_regs, &regs) };
    if rc < 0 {
        panic!("set regs: {}", std::io::Error::last_os_error());
    }
}
