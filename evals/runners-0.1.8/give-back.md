# The memory given back when the models are let go (the host of this branch)

Host of commit `aa75234` (version 0.1.8), built on each runner in release mode by `bench.yml` (`source=build`), models let go after 6 s idle (the memory run of `bench_host.py`: 30 texts typed, then wait). **with**: as the branch builds it, the host gives freed memory back to the system when the models are let go (glibc `malloc_trim(0)`, as 0.1.7 did on Linux; on macOS the new `malloc_zone_pressure_relief(NULL, 0)`). **without**: the same commit with that call removed (`without_give_back=yes`; the workflow deletes the call before building). MB. Linux: own (`RssAnon`) and mapped (`RssFile`). macOS: resident size, and the **physical footprint** (`proc_pid_rusage`'s `ri_phys_footprint`, which `vmmap -summary`'s "Physical footprint" matched in every record), which is the number of Activity Monitor's Memory column.

| runner | setup | host | models loaded | models let go |
|---|---|---|---|---|
| macos-15 | small model alone | without | 473 resident; **footprint 69** | 287 resident; **footprint 12** |
| macos-15 | small model alone | with | 526 resident; **footprint 67** | 165 resident; **footprint 4** |
| ubuntu-24.04 | small model alone | without | 191 own, 196 mapped | 158 own, 10 mapped |
| ubuntu-24.04 | small model alone | with | 196 own, 196 mapped | 40 own, 10 mapped |
| ubuntu-24.04 | both models | without | 195 own, 196 mapped | 128 own, 10 mapped |
| ubuntu-24.04 | both models | with | 205 own, 196 mapped | 47 own, 10 mapped |

## What it shows

* **macOS: what a Mac user sees is the footprint, and it was small already.** The 340 MB "resident" of the first runs is mostly pages of the model files that the process has mapped (clean pages the system can take back at any time); they are in the resident size and not in the physical footprint. Without the call the host's footprint was **69 MB with the models loaded and 12 MB after they were let go** (resident 473 and 287 MB). With the call (`malloc_zone_pressure_relief`): **67 MB loaded and 4 MB let go** (resident 526 and 165 MB). So the call takes the footprint at idle from 12 to 4 MB and the resident size from 287 to 165 MB; the resident 165 MB left is not heap the host holds (the footprint says so) but the mapped file pages. One run of each on a virtual Apple M1 (run ids 46874182302 without, 46876633724 with); the resident size loaded differs by 53 MB between them, which is the spread of this number from one run to the next (the 0.1.7 runs had 524 to 530 MB loaded and 338 to 344 let go, the 0.1.8 build without the call 473 and 287).
* **Linux (glibc): `malloc_trim` was already in 0.1.7; here it is shown by taking it out.** Without it the host's own memory after the models were let go was 158 MB (small model alone) and 128 MB (both models), with it 40 and 47 MB. The mapped part is 10 MB either way. All four Linux jobs ran on an Intel Xeon 6975P-C.
* The cold start (first answer after the models were let go, three tries) was not changed by the call on the Mac: 1,372 / 995 / 1,060 ms with it, 1,225 / 974 / 1,141 ms without.
* Nothing was done for Windows (the working set there goes down to 14 to 33 MB after the unload in the 0.1.7 runs).
* The latency step ran on every 20th text only here (`every=20`): these runs are about memory.
