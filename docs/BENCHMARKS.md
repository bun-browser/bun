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

Right after ten sites load, Bun and Chrome are close. Once a minute Bun
[unloads background pages](DEVELOPMENT.md#startup-and-resource-use) that have
been idle for at least two minutes, so after four minutes it holds about a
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
- **Ten sites:** the ten URLs in [`browser_bench.py`](../scripts/bench/browser_bench.py)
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
python scripts/bench/browser_bench.py --work bench-out --speedometer Speedometer --chrome PATH\chrome.exe --firefox PATH\firefox.exe --zen PATH\zen.exe
```

The script needs Windows and Python 3. It writes `bench-out/results.json` and
opens and closes browser windows for about half an hour. It uses its own
profiles and leaves your browser data alone. After updating the figures in
[`charts.py`](../scripts/bench/charts.py), run it to redraw the charts.
