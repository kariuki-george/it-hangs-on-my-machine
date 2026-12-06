# it hangs on my machine

My attempt to build a small vm monitor.
It talks to Linux KVM through `/dev/kvm` and raw `ioctl`s. The only dependency is `libc`, for `ioctl` and `mmap`.

The point is to learn how virtualization works by building the smallest thing that can run, a guest. Firecracker-shaped, with none of the production pieces yet.

## Goal

Boot a real Linux kernel in this process, with a serial console and a virtio block device, still using raw KVM ioctls.

## What a run is

This process is the monitor. The guest is not its own process.

1. Open `/dev/kvm` and check the API version (12).
2. `KVM_CREATE_VM` returns a file descriptor for a VM object inside the host kernel.
3. `mmap` one page (4096 bytes) and register it with `KVM_SET_USER_MEMORY_REGION` at guest physical address 0. Those bytes stay in this process. The guest sees them as its RAM.
4. `KVM_CREATE_VCPU` returns a file descriptor for one virtual CPU.
5. `mmap` that vCPU descriptor (`MAP_SHARED`, 12288 bytes). The first page is `struct kvm_run`, the mailbox the kernel fills each time the guest stops. The extra two pages are for port-I/O data and coalesced MMIO.
6. Point the vCPU at guest address 0 (`CS.base = 0`, `RIP = 0`) and `KVM_RUN`.

The CPU runs the guest's instructions directly. When the guest executes something the host still owns, the CPU leaves guest mode, the kernel writes `exit_reason` into the mailbox, and `KVM_RUN` returns here.

## Where this is

The guest is seven bytes of real-mode machine code at address 0:

- put `0x3f8` in `dx` (the traditional serial port, 1016 decimal)
- put `'A'` in `al`
- `out dx, al`
- `hlt`

The monitor loops on `KVM_RUN`:

- exit reason 2 (`KVM_EXIT_IO`): print the port and the byte the guest wrote
- exit reason 5 (`KVM_EXIT_HLT`): the guest halted; stop


## References

- [LWN: Using the KVM API](https://lwn.net/Articles/658511/)
- `/usr/include/linux/kvm.h` and `/usr/include/x86_64-linux-gnu/asm/kvm.h`
- `/usr/include/asm-generic/ioctl.h` for how an ioctl request number is packed
