# linux

What a program needs when the Linux kernel starts it directly, as the first
process of a small virtual machine or a container: starting and supervising its
workload, mounting file systems, bringing up the network, powering off.
`import linux`.

Every function is declared `@targets(linux)`: it exists on the native build for
Linux, and a build for anything else refuses it at check time (E081). A program
for several systems keeps an entry file for each (`src/main.almd`, and
`src/main_linux.almd` that imports `linux`) and builds the one it needs; both
share one `almide.toml`.
The design is recorded in ADR-0044.

## The first process and its workload

The kernel treats process 1 unlike any other. A signal whose default action
ends a process does nothing to it. A process whose parent has ended becomes its
child, and stays a zombie until it is waited for. When it exits, the kernel
panics. So process 1 does little, and starts the real work as a child:

```almd check
import env
import linux
import process

effect fn stand() -> Int = match linux.wait_workload(60000)! {
  some(code) => code,
  none => {
    eprintln("still running")
    stand()!
  },
}

effect fn main() -> Unit = {
  if process.pid() == 1 then {
    let _ = linux.start_workload("/proc/self/exe", env.args())!
    let code = stand()!
    eprintln("ended with ${code}")
    linux.power_off()!
  } else println("the program itself")
}
```

`start_workload` starts an executable, which may be this one, and never forks,
so it may be called at any point. From then until `wait_workload` answers the
exit code:

- SIGHUP, SIGINT, SIGQUIT, SIGUSR1, SIGUSR2 and SIGTERM sent to this process
  are kept and passed on to the workload by `wait_workload`. One this process
  ignores stays ignored.
- a process whose parent ended is handed to this process, as it always is to
  process 1 (`PR_SET_CHILD_SUBREAPER`), and `wait_workload` waits for it.

`wait_workload(timeout_ms)` answers `some(code)` when the workload has ended:
its exit code, or 128 and the signal that ended it, as a shell reports it. It
answers `none` when the time is up first, which is where a program reports or
checks something before it waits again. 0 waits until the workload ends.

A program has one workload at a time. `wait_workload` waits for every child, so
a `process.start` child's outcome is not read beside it.

`power_off` writes file systems to disk and turns the machine off. Only process
1 may: from any other process it is an err. In a container or another pid
namespace it ends that namespace, not the machine.

## Setting a system up

```almd check
import fs
import linux
import net

effect fn main() -> Unit = {
  fs.mkdir_p("/proc")!
  linux.mount(linux.Mount { source: "proc", target: "/proc", fstype: "proc", nosuid: true, nodev: true, noexec: true })!
  linux.mount(linux.Mount { source: "devtmpfs", target: "/dev", fstype: "devtmpfs", nosuid: true, data: "mode=0755" })!
  linux.interface_up("lo")!
  linux.add_address("eth0", net.parse_ip("10.0.0.2")!, 24)!
  linux.interface_up("eth0")!
  linux.set_default_route("eth0", net.parse_ip("10.0.0.1")!)!
}
```

An address the interface already has, and a default route already set, are ok:
the kernel may have set them itself from `ip=` on its command line.

## Permissions

Changing the system is the `System` capability. It has no parent and no other
grant implies it. `start_workload` needs `Proc` too, with the program in the
`proc` list:

```toml
[permissions]
allow = ["System", "Proc"]
proc = ["/proc/self/exe"]
```

## Errors

No function panics: a first process that panics stops the kernel. What the
kernel refuses is an err naming the call and its operand, then the system's own
text: `linux.mount("proc", "/proc"): Operation not permitted (os error 1)`.

<!-- BEGIN GENERATED SIGNATURE INDEX (make stdlib-docs) — do not edit by hand -->

## Signature index (8 functions)

```
// Starts program with args as this process's workload and returns its pid at once. From here until wait_workload answers its exit code, SIGHUP, SIGINT, SIGQUIT, SIGUSR1, SIGUSR2 and SIGTERM sent to this process are kept for the workload (one this process ignores stays ignored), and this process is the one a process whose parent ended is handed to, as process 1 always is. The workload has this process's terminal, environment and directory. err when the program cannot start, with the signals as they were, or when a workload is already running.
// @since unreleased
effect linux.start_workload(program: String, args: List[String]) -> Int

// Passes the kept signals on to the workload and waits for every child that ends, for at most timeout_ms (0: until the workload ends). some(code) when the workload has ended, its exit code or 128 and the signal that ended it, as a shell reports it; none when the time is up first, and the next call goes on. Any other child of this process is waited for too, so a process.start child's outcome is not read beside it.
// @since unreleased
effect linux.wait_workload(timeout_ms: Int) -> Option[Int]

// Writes every file system's data to its disk and powers the machine off. Only process 1 may: from any other process it is an err. In a container or another pid namespace it ends that namespace and not the machine.
// @since unreleased
effect linux.power_off() -> Unit

// Nanoseconds since the kernel started, the time it was suspended included.
// @since unreleased
effect linux.since_boot_ns() -> Int

// Mounts m.source on the directory m.target.
// @since unreleased
effect linux.mount(m: Mount) -> Unit

// Brings the network interface up. The loopback interface "lo" gets 127.0.0.1 with it.
// @since unreleased
effect linux.interface_up(interface: String) -> Unit

// Gives the interface the address, in a network of prefix bits (24 is the netmask 255.255.255.0). An address it already has is ok.
// @since unreleased
effect linux.add_address(interface: String, address: IpAddr, prefix: Int) -> Unit

// Sends what has no route of its own through gateway, reached on the interface. A default route of the same metric is replaced.
// @since unreleased
effect linux.set_default_route(interface: String, gateway: IpAddr) -> Unit
```

## Type index (1 types)

```
// What to mount and where, in mount(8)'s words: source is a device or, for a kernel file system, a name; data is the file system's own options ("mode=0755").
// @since unreleased
type linux.Mount = { source: String, target: String, fstype: String, nosuid: Bool, nodev: Bool, noexec: Bool, readonly: Bool, data: String }
```

<!-- END GENERATED SIGNATURE INDEX -->
