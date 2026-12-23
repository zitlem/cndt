# Performance

How the slow jobs are timed, what was measured, and what is left to do.

## Timing

```text
cargo test --release -p cndt-api --test timings -- --ignored --nocapture
```

| Variable | Effect |
| --- | --- |
| `CNDT_TIMINGS_RUNS` | Runs per job (5) |
| `CNDT_TIMINGS_ONLY` | Only jobs whose name contains this |
| `CNDT_TIMINGS_OUT` | Directory for everything made; compare two versions with `diff -r` |

Each run opens a saved project in a fresh session, so nothing is left over from an earlier run. Two runs of one job that differ fail the test. The harness spends about a minute building its parts first.

## Results, 2026-12-23

Apple M4 (10 cores), macOS, release profile, median of 3 runs, in seconds. All 12 outputs are byte-identical before and after. Not measured on Windows or Linux.

| Job | Before | After | Change |
| --- | ---: | ---: | ---: |
| Rebuild the large part | 1.30 | 1.30 | 0% |
| Simulate the large part | 241.2 | 62.8 | −74% |
| Post the large part | 60.8 | 16.0 | −74% |
| Adaptive toolpath | 2.14 | 1.67 | −22% |
| Adaptive post | 13.02 | 10.25 | −21% |
| Surface toolpath | 1.94 | 1.36 | −30% |
| Surface toolpath, part already drawn | 1.94 | 1.35 | −30% |
| Surface post | 12.96 | 9.43 | −27% |
| Rough toolpath | 1.88 | 1.30 | −31% |
| Rough post | 11.53 | 7.98 | −31% |
| Waterline toolpath | 192.0 | 74.0 | −61% |
| Pencil toolpath | 2.92 | 2.62 | −10% |

What changed:

- The part's heights (ray casts against the exact solid) are probed on all cores. Each ray writes its own slot, so the thread count cannot change the answer.
- Waterline's chord and crossing checks ask whether the ball clears a level instead of how high it sits.
- Adaptive clearing works out each step's crescent once and stops counting when a step is already too wide.

## Tried and not kept

**`lto = "fat"` with `codegen-units = 1`.** No measurable gain in any job (most of the time is in OpenCascade, which LTO cannot reach). Output was identical.

| | Default | LTO |
| --- | ---: | ---: |
| Clean build, CLI | 20 s | 44 s |
| Clean build, desktop app | 55 s | 104 s |
| Rebuild after touching `cndt-geom` | 20 s | 78 s |
| `cndt` binary | 10.4 MB | 7.7 MB |
| Desktop binary | 21.1 MB | 14.3 MB |

The smaller binaries are the only reason to revisit it, for release builds alone.

**Skipping cells the tool cannot lower in the simulation sweep.** About 7% on one job and nothing on the others: not worth changing the collision check.

## Proposed, not done

1. **Plan once per post.** One `post` plans the same setup about five times: the program, the simulation, the tool list, the read-back and the final output. That is why posting takes several times as long as drawing the toolpath. Sharing one plan within one request would be the largest gain left. It changes how the safety gate is built, so it needs a decision first.
2. **Waterline levels on several threads.** Each level is independent; appending them in order keeps the output. The move limit would have to stop the same way.
3. **Waterline straightening.** `fewer` rechecks the whole chord each time it lengthens a run, which grows with the square of the run. A faster test must keep the same points.

## A difference in output found while timing (not fixed)

A surfacing or roughing toolpath can differ between a part that has been drawn and one that has not. The app draws the part; `cndt post` does not. On an 80 × 60 × 25 block with its top edges filleted, the surface program is 826,077 bytes reaching Z−25 from the command line and 567,123 bytes reaching Z−10 after drawing.

Cause: `sample_part` means to sample just inside the part's box but clamps to the box padded by the tool's reach. 799 samples then lie exactly on the part's outline, where a ray grazes a wall, and OpenCascade finds the top edge only once the part has been triangulated. Clamping to the inner box should remove it. That changes output, including golden files, so every changed line needs review (safety gate 3). This breaks architecture rule 11.
