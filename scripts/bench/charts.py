"""Draw the charts in docs/assets/bench from the figures in docs/BENCHMARKS.md."""
import os

OUT = os.path.join(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))), "docs", "assets", "bench")
FONT = "'Rubik', 'Segoe UI Variable Text', 'Segoe UI', system-ui, -apple-system, sans-serif"
W, PAD, LABEL_W, VALUE_W = 880, 40, 120, 110
TEXT, SOFT, MUTED, ACCENT = "#e8eaf2", "#b9bfd2", "#858ca3", "#9db8ff"
OTHER, TRACK, BORDER = "#4a5273", "#1d2030", "#343b56"


def fmt(v, unit):
    return f"{v:,} {unit}".strip()


def chart(name, title, subtitle, rows, unit, legend=None, note=None):
    """rows: (label, [values]); the first row is Bun. legend: one label per value."""
    series = len(rows[0][1])
    bar_h, bar_gap, row_gap = (22, 6, 26) if series > 1 else (28, 0, 20)
    row_h = series * bar_h + (series - 1) * bar_gap
    top = 118 if legend else 96
    h = top + len(rows) * row_h + (len(rows) - 1) * row_gap + (64 if note else 40)
    x0 = PAD + LABEL_W
    track = W - PAD - VALUE_W - x0
    peak = max(max(v) for _, v in rows)
    o = [
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{h}" viewBox="0 0 {W} {h}" role="img" aria-label="{title}" font-family="{FONT}">',
        '<defs>',
        '<linearGradient id="bg" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#131622"/><stop offset="0.55" stop-color="#11131c"/><stop offset="1" stop-color="#10121a"/></linearGradient>',
        f'<radialGradient id="glow" cx="0.5" cy="0" r="0.9"><stop offset="0" stop-color="{ACCENT}" stop-opacity="0.13"/><stop offset="1" stop-color="{ACCENT}" stop-opacity="0"/></radialGradient>',
        f'<linearGradient id="bun" x1="0" y1="0" x2="1" y2="0"><stop offset="0" stop-color="#7f9ff5"/><stop offset="1" stop-color="{ACCENT}"/></linearGradient>',
        '</defs>',
        f'<rect x="0.5" y="0.5" width="{W - 1}" height="{h - 1}" rx="18" fill="url(#bg)" stroke="{BORDER}"/>',
        f'<rect x="0.5" y="0.5" width="{W - 1}" height="{h - 1}" rx="18" fill="url(#glow)"/>',
        f'<text x="{PAD}" y="50" font-size="22" font-weight="600" fill="{TEXT}">{title}</text>',
        f'<text x="{PAD}" y="74" font-size="14" fill="{MUTED}">{subtitle}</text>',
    ]
    if legend:
        lx = PAD
        for i, text in enumerate(legend):
            op = 0.45 if i == 0 else 1
            o.append(f'<rect x="{lx}" y="90" width="14" height="14" rx="4" fill="{ACCENT}" opacity="{op}"/>')
            o.append(f'<text x="{lx + 22}" y="102" font-size="13" fill="{SOFT}">{text}</text>')
            lx += 40 + len(text) * 7.4
    y = top
    for r, (label, values) in enumerate(rows):
        bun = r == 0
        o.append(f'<text x="{PAD}" y="{y + row_h / 2 + 5}" font-size="16" font-weight="{600 if bun else 500}" fill="{TEXT if bun else SOFT}">{label}</text>')
        for i, v in enumerate(values):
            by = y + i * (bar_h + bar_gap)
            w = max(8, track * v / peak)
            op = 0.45 if series > 1 and i == 0 else 1
            fill = "url(#bun)" if bun else OTHER
            o.append(f'<rect x="{x0}" y="{by}" width="{track}" height="{bar_h}" rx="{bar_h / 2}" fill="{TRACK}"/>')
            o.append(f'<rect x="{x0}" y="{by}" width="{w:.1f}" height="{bar_h}" rx="{bar_h / 2}" fill="{fill}" opacity="{op}"/>')
            o.append(f'<text x="{x0 + track + 14}" y="{by + bar_h / 2 + 5}" font-size="15" font-weight="{600 if bun else 500}" fill="{ACCENT if bun else SOFT}">{fmt(v, unit)}</text>')
        y += row_h + row_gap
    if note:
        o.append(f'<text x="{PAD}" y="{h - 26}" font-size="12.5" fill="{MUTED}">{note}</text>')
    o.append('</svg>')
    os.makedirs(OUT, exist_ok=True)
    with open(os.path.join(OUT, name), "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(o) + "\n")


chart("memory-ten-sites.svg", "Memory with ten sites open", "Megabytes. Lower is better.",
      [("Bun", [1377, 522]), ("Chrome", [1441, 1432]), ("Firefox", [2261, 2195]), ("Zen", [3127, 3019])], "MB",
      legend=["after 1 minute", "after 4 minutes"],
      note="One run. Bun unloads background tabs that have been idle for two minutes.")

chart("memory-one-tab.svg", "Memory with one tab", "Megabytes, 30 seconds after launch. Lower is better.",
      [("Bun", [162]), ("Chrome", [154]), ("Firefox", [513]), ("Zen", [599])], "MB",
      note="Mean of two runs.")

chart("speedometer.svg", "Speedometer 3.1", "Score. Higher is better.",
      [("Bun", [15.6]), ("Chrome", [15.1]), ("Firefox", [11.5]), ("Zen", [11.6])], "",
      note="One run, ±1.0 to ±1.5 points. Bun on Windows and Chrome share the Chromium engine.")
