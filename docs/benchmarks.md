# Replay performance on Windows

## Full replay runs

How long does it take to process a recording from disk to the end without drawing it? These are median wall times for five runs per program on an Intel Core i5-13600KF. The ratio is the WA.exe median divided by the OpenWorms median, calculated before rounding.

| Recording | Map (pixels) | W:A game time | WA.exe 3.8.1 | OpenWorms CLI | Ratio |
| --- | ---: | ---: | ---: | ---: | ---: |
| Kawoosh, RubberWorm 0.0.1.12 | 2000 × 4000 | 28:45.26 | 9.965 s | 6.496 s | 1.53× |
| TheWalrus vs PejaxTdC | 2256 × 1808 | 19:49.20 | 0.436 s | 0.364 s | 1.20× |
| Struzak | 1920 × 696 | 07:03.08 | 0.210 s | 0.089 s | 2.37× |

The Kawoosh recording simulates at about **266× real time** in the CLI. That's the duration of the match divided by the time to process it. The comparison with WA.exe on that same file is **1.53×**.

### Method

We built OpenWorms 0.5.0 from the working tree with Rust 1.100.1 and `cargo build --locked --release -p openworms-cli`. Each program ran once per recording before timing. Then we ran five paired trials, alternating which program went first. Each trial launched a fresh process, with the files already in the OS cache.

```powershell
# Use a scratch copy of the replay. WA.exe writes a log beside it.
& .\WA.exe /nowk /pxbugemu=off /quiet /getlog $replay
& .\openworms-cli.exe $replay
```

The timer covered process launch through exit, including setup and file I/O. WA.exe ran from a separate installation copy with progress output discarded. It exported a text log. OpenWorms checked the replay and printed a summary. These commands do different work, so the ratios describe the two complete workflows. Startup costs matter especially on the shorter runs. Neither command measures rendering speed or interactive seeking.

All three logs reported a round end without checksum errors. OpenWorms matched the opening checks and 206, 78 and 38 periodic checks respectively. W:A's logged round end and the last replay position can differ slightly. The CLI consumed the full input stream, ending at positions 86,315, 59,533 and 21,154.

<details>
<summary>Individual wall times in seconds and file identifiers</summary>

| Recording (SHA-256 prefix) | WA.exe | OpenWorms CLI |
| --- | --- | --- |
| Kawoosh (`e5e5f4e399c9`) | 10.04433, 9.88579, 9.87022, 9.99471, 9.96463 | 7.15377, 6.52263, 6.49579, 6.42520, 6.43780 |
| TheWalrus (`a40bb0c25054`) | 0.44006, 0.43620, 0.43539, 0.43406, 0.43591 | 0.36443, 0.36366, 0.36190, 0.35997, 0.36708 |
| Struzak (`b01bb6fee6cc`) | 0.20827, 0.21005, 0.21382, 0.21192, 0.20793 | 0.08877, 0.08837, 0.08859, 0.08890, 0.08834 |

</details>

## Indexed seeking

How long does it take to jump from the opening position to a turn once the [desktop viewer's index](../packages/ow-viewer/src/seek.rs) is ready?

| Recording | Initial index build | Turns | Median across turns | Slowest turn | Jump to last turn |
| --- | ---: | ---: | ---: | ---: | ---: |
| Kawoosh | 6.67 s | 24 | 299 ms | 1,228 ms | 106 ms at 27:20 |
| TheWalrus | 423 ms | 56 | 9.11 ms | 30.4 ms | 6.05 ms at 19:26 |
| Struzak | 92 ms | 15 | 5.26 ms | 14.6 ms | 1.57 ms at 06:06 |

We measured the native Rust viewer with its `index` feature, a 1920 × 1080 viewport and no graphics or audio. We timed one index build per recording after setup. We then measured five jumps to each turn start, returning to position zero before each jump. We kept the completed index and disabled the separate recent-position cache so repeated jumps couldn't reuse the previous run's intermediate positions.

Each turn's result is the median of those five calls to `seek_replay_frame`. The table shows the median and maximum of those turn results, plus the final turn separately. The five jumps to Kawoosh's last turn took 105.6, 105.9, 106.5, 107.0 and 107.6 ms, sorted by duration.

The viewer restores a saved state and simulates the remaining steps. That distance and the action on screen both matter. Jumping to the turn at 05:47 in the README screenshot took 699 ms, longer than jumping to the last turn.

These timings end when the game state is ready. They exclude UI, drawing and display latency. We didn't measure interactive seeking in WA.exe, a browser or on a phone.
