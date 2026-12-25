# Benchmarks

These figures compare Bun Browser 2.0.5 with Chrome for Testing 159.0.8154.112,
Firefox 162.0.2 and Zen 1.27.1b. All four ran on the same laptop in December 2026.
They describe one machine and are not a general ranking.

| Test | Bun | Chrome | Firefox | Zen |
| --- | --- | --- | --- | --- |
| Memory with one tab, MB | 162 | 154 | 513 | 599 |
| Memory with ten sites after 1 minute, MB | 1,377 | 1,441 | 2,261 | 3,127 |
| Memory with ten sites after 4 minutes, MB | 522 | 1,432 | 2,195 | 3,019 |
| Speedometer 3.1, score | 15.6 ± 1.0 | 15.1 ± 1.2 | 11.5 ± 1.0 | 11.6 ± 1.5 |
| Launch to a loaded page, seconds | 1.12 | 0.61 | 3.03 | 4.16 |

Lower is better except for Speedometer.

## Memory

<img src="assets/bench/memory-one-tab.svg" alt="Memory with one tab: Bun 162 MB, Chrome 154 MB, Firefox 513 MB, Zen 599 MB" width="100%">

With one local page open, Bun and Chrome use about the same amount of memory,
roughly a third of what Firefox and Zen use.

<img src="assets/bench/memory-ten-sites.svg" alt="Memory with ten sites after 1 and 4 minutes: Bun 1,377 and 522 MB, Chrome 1,441 and 1,432 MB, Firefox 2,261 and 2,195 MB, Zen 3,127 and 3,019 MB" width="100%">

Right after ten sites load, Bun and Chrome are close. Bun 2.0.5 checked once
a minute for [background pages](DEVELOPMENT.md#startup-and-resource-use) that
had been idle for at least two minutes, so after four minutes it held about a
third of Chrome's memory and a quarter of Firefox's. Returning to an unloaded
tab reloads its URL. These measurements predate the checks for filled forms
and the **Keep tab awake** option. Pages kept open by these protections still
consume memory. See the [separate private process measurements](PRIVACY.ru.md#как-проверяли-и-сколько-это-стоит).

## Page speed

<img src="assets/bench/speedometer.svg" alt="Speedometer 3.1: Bun 15.6, Chrome 15.1, Firefox 11.5, Zen 11.6" width="100%">

On Windows, Bun renders pages with WebView2, which is Chromium. Its Speedometer
score matches Chrome within the margin of error. Both score about a third
higher than Firefox and Zen. The Linux build uses WebKitGTK and was not measured.

## Startup

Bun takes 1.12 seconds from process start to a loaded local page. That is
2.7 times faster than Firefox and 3.7 times faster than Zen, and 1.8 times
slower than Chrome.

## Method

- **Machine:** Fujitsu Lifebook U7411, Core i5-1135G7, 16 GB of RAM, Windows 10 Pro,
  on mains power with the Balanced plan. Other applications were running.
- **Builds:** `target/release/bun-browser.exe` with its embedded WebView2,
  Chrome for Testing and Firefox unpacked without installation, and an installed Zen.
- **Profiles:** each browser used a new profile with default settings. Firefox
  and Zen had their first-run pages and crash recovery turned off. Bun's Shield
  stayed on, as it is by default. The other browsers had no content blocker.
  Each profile was created by one launch before the measurements.
- **Memory:** the sum of private working sets of the browser's process tree,
  the figure Task Manager shows as Memory.
- **One tab:** a local page, measured 30 seconds after launch. Two runs, mean
  shown. Chrome ranged from 149 to 159 MB, Firefox from 462 to 563 MB, Zen from
  483 to 716 MB. Bun measured 162 MB both times.
- **Ten sites:** the ten URLs in [`bench.rs`](../crates/build/src/bench.rs)
  opened at launch, measured after 60 and 255 seconds. One run.
- **Speedometer:** a local checkout of [Speedometer 3.1](https://github.com/WebKit/Speedometer/tree/release/3.1),
  ten iterations. One run.
- **Startup:** time from process creation until a page served from 127.0.0.1
  reports its `load` event. Median of seven launches.

## Limits

- The ten sites change between runs and serve different content to different
  browsers. Treat those figures as approximate.
- Startup was measured with the browser files already in the system cache.
  A cold start after a reboot was not measured.
- Chrome for Testing is Google's automation build of Chrome. An installed
  Chrome with a signed-in profile can behave differently.
- Most tests ran once. Small differences, such as Bun and Chrome in the
  one-tab test, are within run-to-run variation.

## Reproduce

Build Bun first. Then pass the other browsers and a Speedometer checkout:

```text
git clone --depth 1 --branch release/3.1 https://github.com/WebKit/Speedometer.git
cargo bun bench --work bench-out --speedometer Speedometer --chrome PATH\chrome.exe --firefox PATH\firefox.exe --zen PATH\zen.exe
```

The Rust tool runs on Windows. It writes `bench-out/results.json` and
opens and closes browser windows for about half an hour. It uses its own
profiles and leaves your browser data alone. After updating the figures in
[`charts.rs`](../crates/build/src/charts.rs), run `cargo bun charts` to redraw the charts.

To compare two Windows builds with identical page content, use different empty
work directories and pass each EXE via `--bun`:

```text
cargo bun bench --tests idle,local --work target/bench-a --bun PATH\bun-browser.exe
```

`local` checks that all ten loopback documents report loading, then samples
the process tree at 25, 60, 145 and 200 seconds. Each document has 2,000 sections.
`mem_mb` is private working set in MiB. `cpu_s` and `gpu_engine_s` are
cumulative seconds for **surviving processes**; GPU time adds all reported
engines, which can run concurrently. GPU counters can be unavailable. A drop
after a renderer exits does not indicate negative work. Compare time deltas
only over intervals with the same processes. These probes are separate from
the historical figures above.

`--tests minimized` opens two local documents. It samples the test window
at 20 seconds, minimizes it, samples it at 55 seconds, restores it and
samples again at 75 seconds. Leave the test window alone during the run.

## Windows resource use after the 2.2.0 release

The original portable 2.2.0 release (`cb72f38`) and the updated release
build used WebView2 Fixed Version 159.0.4402.78 and separate copies of
the same benchmark profile. Both builds reported version 2.2.0. The
figures below are private working sets in MiB on one Windows machine.
These probes use local pages with no unsaved edits, audio or downloads.

### Minimizing a window with two tabs

| Window state | Run 1: original → updated | Run 2: original → updated |
| --- | ---: | ---: |
| Visible, 20 s | 227.1 → 239.4 | 238.0 → 235.5 |
| Minimized for 35 s | 136.2 → 51.9 | 143.3 → 51.3 |
| Restored for 20 s | 166.8 → 113.4 | 172.9 → 107.7 |

With the window minimized, the working set was 62–64% smaller. The
second run reversed the build order. Both builds kept all 15 processes
in that run. Windows can reclaim or page out memory, so a lower working
set need not mean a smaller total allocation. The desktop test checks
that restoring the window retains the same page and resets the controls'
WebView2 memory target to `Normal`.

### Background tabs

| Time from launch | Original | Updated | Difference |
| --- | ---: | ---: | ---: |
| One local document, 30 s | 184.5 | 189.7 | +5.2 |
| Ten local documents, 25 s | 290.3 | 298.1 | +7.8 |
| Ten local documents, 60 s | 378.8 | 386.6 | +7.8 |
| Ten local documents, 145 s | 375.1 | 252.1 | −123.0 |
| Ten local documents, 200 s | 243.5 | 250.6 | +7.1 |

At 145 seconds the updated build had released nine background renderers
(15 processes versus 24), saving 33% of the working set. The original
build reached 15 processes by 200 seconds. The benefit is earlier
reclamation. At other sample times the updated build used 5–8 MiB more.

The final pair ran without concurrent compilation. At 60 seconds with
ten pages, CPU time went from 8.80 to 7.91 seconds and GPU engine time
from 0.135 to 0.118 seconds. Two earlier pairs tested the scheduler and
Shield cache during development, with other builds running. They showed
the same early reclamation at 145 seconds (372.7 → 246.2 and 377.1 → 248.1
MiB), but CPU time at 60 seconds varied in direction (9.80 → 12.27 and
10.44 → 8.64 seconds). These probes do not establish a general CPU or GPU
improvement.

## Windows shell experiment

`cargo run -p bun-browser --example native_shell -- --suspend-check` opens a
local form in a single WebView under a native menu, edits the form, hides the
view, confirms `TrySuspend` and reads the value after `Resume`. Without the
flag, the menu controls reloading, suspending and resuming manually. To
measure this example, build it with `--release` and pass
`--tests idle --bun target/release/examples/native_shell.exe` to `cargo bun bench`.
Use the same WebView2 version for both measurements.

This example has no production tabs, extensions, Shield, password manager or
session handling. It accepts only the local probe and its own test document.
It measures the cost of a minimal window. It cannot predict the savings of a
feature-complete native interface. The browser continues to use Dioxus and
the WebView2 memory target for hidden views.

One 30-second run with the Windows release example and the same Fixed
Version runtime measured 74.1 MiB across eight processes. The automated
form check also confirmed that the edited value survived suspension.
