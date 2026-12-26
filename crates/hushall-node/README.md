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
Before it starts anyone's work, it reads the device list: a device that was removed or left, a device that never joined, or one with no grant gets no work.
When a device is removed or leaves, the node forgets its secret, its address and every introduction with it.

```text
hushall-node --id NAME --control ADDR --state DIR [--listen ADDR] [--loopback]
             [--clock-offset-ms N] [--lease-ms N] [--step-ms N] [--tick-ms N]
             [--call-timeout-ms N] [--probe-timeout-ms N]
             [--ability WORD]... [--peer KEY-ID=HOST:PORT]...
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
A node's `--id` is only its name, for logs. Its id in the household is its record key (`record.key` in its state folder, made once), written as URL-safe base64.
The bench reads each id from the node (`/control/state`) and uses it for every record key, peer and value.
Studio is the first computer: the bench tells every node the household's `Root` (Studio's id and the owner key's public half; `/control/trust`), as a joining device learns it. The owner key itself, which the recovery code is, stays with the bench, as with a person.

1. Join and converge: Studio admits itself and every other device, each with only its kind (`{"kind": "mac"}`). Each names itself once it holds its admission. The devices whose clocks agree hold the same household, with Studio first.
2. The runner sleeps: Studio's lid closes and its process stops (SIGSTOP to the bench's own child, or `docker pause`). The iPhone starts the run again on Air, the next computer in the order, and says Studio was down.
3. The woken runner stops as slept before another step: no step of Studio's attempt comes after its lease ended, or after Air's first step.
4. A partition heals to one winner: Cloud goes offline (its listener closes, or `docker network disconnect`), two devices set the same runner apart, and after the cut heals every device keeps the later edit. Studio's edit is later by the stamp its own answer reports, not by a sleep.
5. A clock ten minutes off is heard: its signed calls get the other's time and go through. Each off computer learns how far off it is and stamps its edits by the others' time; the computers whose clocks agree are moved by nothing. Fast names itself only now, and every device takes the edit in at once. Once both clocks are set right, what they write is taken in at once.
6. A computer that lies changes nobody's membership: Air, which stands, sends Studio and Late twelve records signed with its own key (`/control/lie`). They admit a ghost, remove Studio, Cloud and Late, label Air and Studio, rename Studio and grant Air work, each as Air or stamped as Studio. Studio and Late refuse all twelve (six not Air's to write, six forged) and count them. Air's own copy refuses the same edits. After Studio's next record reaches everyone, every device holds the same membership as before, and none holds a lie.
7. An introduction comes only from the first computer: Air introduces the iPhone and Late, and neither takes it. Late's lid closes; Studio introduces the two. The iPhone takes its half at once, Late when it wakes, and nothing comes twice. The iPhone then exchanges with Late directly.
8. The first computer removes a computer: Air cannot remove Cloud, and Studio cannot remove itself. Studio introduces Cloud and Late, then removes Cloud. Every other device learns it, stops listing Cloud, and drops its link and introduction with Cloud; Studio drops the introduction waiting for Cloud. Cloud's exchange and its run are refused, and Studio starts no work for it.
9. A device leaves: the iPhone writes its own leave. Every other device learns it left, drops its link, and Late drops its introduction to it. The iPhone's exchanges and its run are refused, and its own copy takes no more edits from it.
10. The first computer is stolen: Studio stays awake in the wrong hands. A wrong code on Air changes nothing. With the code (`/control/become-first`) Air becomes the first computer, names a new owner key, which signs too, and keeps Late alone. The code typed is used up: neither Air nor Late takes it again. Late learns it over the secret the two already share: nobody links again. Studio and Fast are out, and nothing Studio signs after (a ghost, itself again, Late and Air removed) is heard.
11. No code: Studio goes offline for good. Air starts over (`/control/start-over`): a new key, so a new id, and a new group whose first computer is Air. A new phone, the iPad, learns Air as its first computer, gets a secret with it, and Air admits it. The two converge. Late, of the old group, is then linked with the new Air and they exchange both ways: each refuses the other, which is in another household.

Every wait is a bound on polling a node's own report, never a sleep that hopes.
The loopback level also runs as the integration test `tests/it/loopback.rs` (Unix only: it needs SIGSTOP).
The Docker level builds the node inside the image (`bench/Dockerfile`, base images pinned by digest), so no cross toolchain is needed. The network's addresses lie in Tailscale's range, so the nodes keep the product's tailnet rule.
Everything the bench starts, it removes: processes by their exact id, and the containers, network and image by name.

## Licence

MPL-2.0, as the repository.
