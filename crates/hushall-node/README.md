# hushall-node

A headless member of a hushåll household, and the bench that runs several of them on one computer.
It is a test program: it is never published (`publish = false`) and never shipped in an application.
The workspace check `cargo xtask check-hushall-boundary` refuses any other manifest that depends on it, and any app bundle that names it.

## The node

`hushall-node` is one device: its household on disk (a JSON file, written then renamed), a household listener (hushall-http), and two threads.
One thread exchanges with each peer it knows, every tick.
The other follows the runs this device asked for. It starts the next attempt only when the runner said, signed, that the last one is over, or when the longest that one can last has passed.
It stamps its household edits by its wall clock corrected by what its peers' signed clocks said (`hushall::Corrected`), and holds back records by the same clock; its leases and its daily limits read its own clocks.
Its runner is a counting runner: it counts to a number, one step at a time, each at a price, and asks its hold before each step (`hushall::remote::Hold`). After each exchange two devices tell each other, signed, that they are there (`/v1/near`). That word, and every signed ask or answer, is a contact; a call that only the link's secret signs is none, and its own steps are none.
Before it starts anyone's work it makes every check of `hushall::remote::take`, and keeps a row on disk (`runs.json`, synced before it answers). An end it cannot write it tries again every tick. A run belongs to the device that asked: every ask, a read too, is signed by it, and no other reads or stops the run.
As an asker it ends an attempt only on the runner's signed word or after the whole wait, never on a call that failed.
When a device is removed or leaves, the node forgets its secret, its address and every introduction with it.

```text
hushall-node --id NAME --control ADDR --state DIR [--listen ADDR] [--loopback]
             [--clock-offset-ms N] [--step-ms N] [--tick-ms N]
             [--call-timeout-ms N] [--probe-timeout-ms N]
             [--alone-ms N] [--run-end-ms N] [--fresh-ms N] [--longest-step-ms N]
             [--ability WORD]... [--peer KEY-ID=HOST:PORT]...
hushall-node ctl --state DIR PATH     (body on stdin, answer on stdout)
```

A node without `--listen` only calls, as a phone does.
The control listener binds loopback only, and every control call is signed with a key the node writes to its state folder.
Closing the lid (`/control/lid`) stops the node's monotonic clock, as sleep does on macOS and Linux; a process stopped by a signal, or a paused container, keeps it running otherwise.
A node measures the time of others' work by the system's clock that goes on through sleep (`src/continuous.rs`, the crate's only unsafe code): `CLOCK_MONOTONIC_RAW` on macOS, `CLOCK_BOOTTIME` on Linux, `GetTickCount64` on Windows (not tested through a real sleep). On any other system it takes no work for others.

## The bench

One list of scenarios, two kinds of machines.
The loopback level runs two households at once, each with its own processes, ports and folder: one has scenarios 1 to 4, the other 1 and the rest. The Docker level runs the list in order on one.

```sh
cargo xtask hushall-bench loopback   # processes on 127.0.0.1, ports the system picks; about 12 s
cargo xtask hushall-bench docker     # Linux containers on one Docker network; about a minute warm
```

The devices: Studio, Air and Cloud (computers), an iPhone (calls only), Late (clock 10 minutes slow) and Fast (clock 10 minutes fast). Every two share a secret from the start, but the iPhone and Late: they meet in scenario 14.
A node's `--id` is only its name, for logs. Its id in the household is its record key (`record.key` in its state folder, made once), written as URL-safe base64.
The bench reads each id from the node (`/control/state`) and uses it for every record key, peer and value.
Studio is the first computer: the bench tells every node the household's `Root` (Studio's id and the owner key's public half; `/control/trust`), as a joining device learns it. The owner key itself, which the recovery code is, stays with the bench, as with a person.

1. Join and converge: Studio admits itself and every other device, each with only its kind (`{"kind": "mac"}`). Each names itself once it holds its admission. The devices whose clocks agree hold the same household, with Studio first.
2. The runner sleeps: the iPhone asks Studio for a run of at most 2 seconds. Studio's lid closes and its process stops (SIGSTOP to the bench's own child, or `docker pause`). The iPhone waits until Studio's attempt must be over (2 seconds in which its token was good, the 2 it may last, and half a second for a step). Then it starts the run on Air, the next computer in the order, and says Studio was down.
3. The woken runner stops as slept before another step: no step of Studio's attempt comes after its hold ended, or after Air's first step. Air's attempt takes all its time, and the run is not started again.
4. Cut off: Studio goes offline, awake. It stops as alone within 2 seconds. The iPhone cannot know, and waits. When Studio is back it says how the attempt ended, and only then the iPhone starts the next one.
5. Only the phone is heard: Cloud asks Studio, and then Studio is cut off from every device but the iPhone. Studio goes on past the time it would stop at alone, by the iPhone's signed word. Cloud, which reaches Air, starts no second attempt.
6. A grant withdrawn: Studio's person withdraws the iPhone's grant in the middle of a run. Studio takes no step after it, says why, and the iPhone's run goes to Air. The grant is given again, and the scenario ends once the iPhone holds it.
7. Bad starts: a start sent twice runs once, and stays stopped when sent again after a stop. One passed on by Cloud, altered, signed for another group, meant for Air, signed by Cloud as the iPhone, or stamped ten minutes ahead gets no reason and starts nothing, though its token is good. Asked for again, the token is the same one. A start with another token, and one with another text, are refused with the reason. An ask slipped into an exchange is refused as a message.
8. A run is the asker's: Cloud can neither read nor stop the iPhone's run, over its own link or the iPhone's; its own read and stop of the same run id are of a run of its own.
9. An answer is lost: the iPhone's call fails after Studio took the start. The iPhone does not forget the run, sends the same start again, and learns that it runs. No second attempt begins.
10. A daily limit: Studio gives Cloud a small one. The first run costs less than it allowed, and the rest is free again; the second stops when the money left is spent; the third is refused.
11. A partition heals to one winner: Cloud goes offline (its listener closes, or `docker network disconnect`), two devices set the same runner apart, and after the cut heals every device keeps the later edit. Studio's edit is later by the stamp its own answer reports, not by a sleep.
12. A clock ten minutes off is heard: its signed calls get the other's time and go through. Each off computer learns how far off it is and stamps its edits by the others' time; the computers whose clocks agree are moved by nothing. Fast names itself only now, and every device takes the edit in at once. Once both clocks are set right, what they write is taken in at once.
13. A computer that lies changes nobody's membership: Air, which stands, sends Studio and Late twelve records signed with its own key (`/control/lie`). They admit a ghost, remove Studio, Cloud and Late, label Air and Studio, rename Studio and grant Air work, each as Air or stamped as Studio. Studio and Late refuse all twelve (six not Air's to write, six forged) and count them. Air's own copy refuses the same edits. After Studio's next record reaches everyone, every device holds the same membership as before, and none holds a lie.
14. An introduction comes only from the first computer: Air introduces the iPhone and Late, and neither takes it. Late's lid closes; Studio introduces the two. The iPhone takes its half at once, Late when it wakes, and nothing comes twice. The iPhone then exchanges with Late directly.
15. The first computer removes a computer: Air cannot remove Cloud, and Studio cannot remove itself. Studio introduces Cloud and Late, then removes Cloud. Every other device learns it, stops listing Cloud, and drops its link and introduction with Cloud; Studio drops the introduction waiting for Cloud. Cloud's exchange and its run are refused, and Studio starts no work for it.
16. A device leaves: the iPhone writes its own leave. Every other device learns it left, drops its link, and Late drops its introduction to it. The iPhone's exchanges and its run are refused, and its own copy takes no more edits from it.
17. The first computer is stolen: Studio stays awake in the wrong hands. A wrong code on Air changes nothing. With the code (`/control/become-first`) Air becomes the first computer, names a new owner key, which signs too, and keeps Late alone. The code typed is used up: neither Air nor Late takes it again. Late learns it over the secret the two already share: nobody links again. Studio and Fast are out, and nothing Studio signs after (a ghost, itself again, Late and Air removed) is heard.
18. No code: Studio goes offline for good. Air starts over (`/control/start-over`): a new key, so a new id, and a new group whose first computer is Air. A new phone, the iPad, learns Air as its first computer, gets a secret with it, and Air admits it. The two converge. Late, of the old group, is then linked with the new Air and they exchange both ways: each refuses the other, which is in another household.

Every wait is a bound on polling a node's own report, never a sleep that hopes.
The loopback level also runs as the integration test `tests/it/loopback.rs` (Unix only: it needs SIGSTOP).
The Docker level builds the node inside the image (`bench/Dockerfile`, base images pinned by digest), so no cross toolchain is needed. The network's addresses lie in Tailscale's range, so the nodes keep the product's tailnet rule.
Everything the bench starts, it removes: processes by their exact id, and the containers, network and image by name.

## Licence

MPL-2.0, as the repository.
