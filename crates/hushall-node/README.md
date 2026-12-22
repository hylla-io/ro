# hushall-node

A headless member of a hushåll household, and the bench that runs several of them on one computer.
It is a test program: it is never published (`publish = false`) and never shipped in an application.
The workspace check `cargo xtask check-hushall-boundary` refuses any other manifest that depends on it, and any app bundle that names it.

## The node

`hushall-node` is one device: its household on disk (a JSON file, written then renamed), a household listener (hushall-http), and two threads.
One thread exchanges with each peer it knows, every tick.
The other follows the runs this device asked for, and starts the next attempt on the next computer when a runner stops or goes silent past the takeover time.
It stamps its household edits by its wall clock corrected by what its peers' signed clocks said (`hushall::Corrected`), and holds back records by the same clock; its leases read its own clocks.
Its runner is a counting runner: it counts to a number, one step at a time, and checks its lease before each step.
Before it starts anyone's work, it reads the device list: a removed device, a device that never joined, or one with no grant gets no work.

```text
hushall-node --id ID --control ADDR --state DIR [--listen ADDR] [--loopback]
             [--clock-offset-ms N] [--lease-ms N] [--step-ms N] [--tick-ms N]
             [--call-timeout-ms N] [--probe-timeout-ms N]
             [--ability WORD]... [--peer ID=HOST:PORT]...
hushall-node ctl --state DIR PATH     (body on stdin, answer on stdout)
```

A node without `--listen` only calls, as a phone does.
The control listener binds loopback only, and every control call is signed with a key the node writes to its state folder.
Closing the lid (`/control/lid`) stops the node's monotonic clock, as sleep does on macOS and Linux; a process stopped by a signal, or a paused container, keeps it running otherwise.

## The bench

One list of scenarios, two kinds of machines:

```sh
cargo xtask hushall-bench loopback   # processes on 127.0.0.1, ports the system picks; about 5 s
cargo xtask hushall-bench docker     # Linux containers on one Docker network; under a minute warm
```

The devices: Studio, Air and Cloud (computers), an iPhone (calls only), Late (clock 10 minutes slow) and Fast (clock 10 minutes fast). Every two share a secret from the start, but the iPhone and Late: they meet in scenario 7.
Each node signs its records with its own key (`record.key` in its state folder, made once); the bench tells every node the first device, Studio, and its key (`/control/trust`), as a joining computer learns it.

1. Join and converge: Studio admits every device with its key and kind; each names itself once it holds its admission; the devices whose clocks agree hold the same household.
2. The runner sleeps: Studio's lid closes and its process stops (SIGSTOP to the bench's own child, or `docker pause`). The iPhone starts the run again on Air, the next computer in the order, and says Studio was down.
3. The woken runner stops as slept before another step: no step of Studio's attempt comes after its lease ended, or after Air's first step.
4. A partition heals to one winner: Cloud goes offline (its listener closes, or `docker network disconnect`), two devices set the same runner apart, and after the cut heals every device keeps the later edit.
5. A clock ten minutes off is heard: its signed calls get the other's time and go through. Each off computer learns how far off it is (the middle of what its peers' signed clocks said) and stamps its edits by the others' time; the computers whose clocks agree are moved by nothing. Fast names itself only now, and every device takes the edit in at once; the slow one takes in new records too. Once both clocks are set right, each learns it is off by nothing, and what they write is taken in at once.
6. A removal spreads: the iPhone removes Cloud; every other device learns it; Cloud's exchange is refused, and Studio will not start work for it.
7. An introduction: the iPhone cannot speak to Late. Late's lid closes; Studio introduces the two (`/control/introduce`), each half sealed with the secret that side shares with Studio. The iPhone takes its half at once, Late when it wakes, and nothing comes twice. The iPhone then exchanges with Late directly. Studio removes the iPhone: Late learns it, forgets the secret, and refuses the iPhone.
8. A member that lies is ignored and can be removed: Air sends Studio, signed with its own key, a grant and a name in Studio's name, an admission of a ghost in Studio's name, and a removal of Studio stamped ten minutes ago (`/control/lie`). No honest device takes any of them, and Studio counts the refusal. Studio removes Air; the others learn it, and Air is refused.

Every wait is a bound on polling a node's own report, never a sleep that hopes.
The loopback level also runs as the integration test `tests/it/loopback.rs` (Unix only: it needs SIGSTOP).
The Docker level builds the node inside the image (`bench/Dockerfile`, base images pinned by digest), so no cross toolchain is needed. The network's addresses lie in Tailscale's range, so the nodes keep the product's tailnet rule.
Everything the bench starts, it removes: processes by their exact id, and the containers, network and image by name.

## Licence

MPL-2.0, as the repository.
