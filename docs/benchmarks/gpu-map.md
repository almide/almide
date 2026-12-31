# `fan.map` on the GPU

Measured 2026-12-30 on an Apple M4 Pro (macOS, Metal), `almide run --release`, load average about 9, so read the ratios rather than the times. The program is [gpumap.almd](../../research/benchmark/perf/gpumap/gpumap.almd): 16 rounds of 64-bit multiply-add mixing per element. It maps the same list four times. "First" is the first map of the run, and "after" is the range of the other three.

| elements | one thread | all cores | `--gpu`, first | `--gpu`, after |
|---|---|---|---|---|
| 4,000,000 | 171–181 ms | 34–42 ms | 375 ms | 11–13 ms |
| 100,000 | 4–7 ms | 0–1 ms | 20 ms | under 1 ms |
| 1,000 | under 1 ms | under 1 ms | 19 ms | under 1 ms |

At four million elements the GPU takes about a fifteenth of the time of one thread and a third of the time of all cores.

The first map opens the device and compiles the kernel, so a program that maps a short list once is faster without the flag. The flag does not decide this for the writer: it changes where a map runs and never its answer ([C-502](../contracts/contracts.toml)).

To repeat it: `almide run --release --gpu research/benchmark/perf/gpumap/gpumap.almd -- 4000000`. "One thread" sets `ALMIDE_FAN_SEQUENTIAL=1`.
