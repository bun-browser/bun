//! Published figures in docs/BENCHMARKS.md. Keep the inputs separate from new runs.
use std::{fmt::Write, fs, io, path::Path};

pub fn draw(out: &Path) -> io::Result<()> {
    fs::create_dir_all(out)?;
    let charts = [
        ("memory-ten-sites.svg",chart("Memory with ten sites open", "Megabytes. Lower is better.",
            [[1377.,522.],[1441.,1432.],[2261.,2195.],[3127.,3019.]]," MB",
            "One run. Bun unloads background tabs that have been idle for two minutes.")),
        ("memory-one-tab.svg",chart("Memory with one tab", "Megabytes, 30 seconds after launch. Lower is better.",
            [[162.],[154.],[513.],[599.]]," MB","Mean of two runs.")),
        ("speedometer.svg",chart("Speedometer 3.1", "Score. Higher is better.",
            [[15.6],[15.1],[11.5],[11.6]],"",
            "One run, ±1.0 to ±1.5 points. Bun on Windows and Chrome share the Chromium engine.")),
    ];
    for (name, svg) in charts {
        fs::write(out.join(name), svg)?;
    }
    Ok(())
}

fn chart<const N: usize>(
    title: &str,
    subtitle: &str,
    data: [[f64; N]; 4],
    unit: &str,
    note: &str,
) -> String {
    let (bar, gap, row_gap, top) = if N == 2 {
        (22, 6, 26, 118)
    } else {
        (28, 0, 20, 96)
    };
    let row = N * bar + (N - 1) * gap;
    let h = top + 4 * row + 3 * row_gap + 64;
    let peak = data.iter().flatten().copied().fold(0., f64::max);
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="880" height="{h}" viewBox="0 0 880 {h}" role="img" aria-label="{title}" font-family="'Rubik', 'Segoe UI Variable Text', 'Segoe UI', system-ui, -apple-system, sans-serif">
<defs>
<linearGradient id="bg" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#131622"/><stop offset="0.55" stop-color="#11131c"/><stop offset="1" stop-color="#10121a"/></linearGradient>
<radialGradient id="glow" cx="0.5" cy="0" r="0.9"><stop offset="0" stop-color="#9db8ff" stop-opacity="0.13"/><stop offset="1" stop-color="#9db8ff" stop-opacity="0"/></radialGradient>
<linearGradient id="bun" x1="0" y1="0" x2="1" y2="0"><stop offset="0" stop-color="#7f9ff5"/><stop offset="1" stop-color="#9db8ff"/></linearGradient>
</defs>
<rect x="0.5" y="0.5" width="879" height="{inner}" rx="18" fill="url(#bg)" stroke="#343b56"/>
<rect x="0.5" y="0.5" width="879" height="{inner}" rx="18" fill="url(#glow)"/>
<text x="40" y="50" font-size="22" font-weight="600" fill="#e8eaf2">{title}</text>
<text x="40" y="74" font-size="14" fill="#858ca3">{subtitle}</text>
"##,
        inner = h - 1
    );
    if N == 2 {
        let mut x = 40.;
        for (text, opacity) in [("after 1 minute", 0.45), ("after 4 minutes", 1.)] {
            writeln!(svg,r##"<rect x="{x}" y="90" width="14" height="14" rx="4" fill="#9db8ff" opacity="{opacity}"/>
<text x="{}" y="102" font-size="13" fill="#b9bfd2">{text}</text>"##,x+22.).unwrap();
            x += 40. + text.len() as f64 * 7.4;
        }
    }
    for (i, label) in ["Bun", "Chrome", "Firefox", "Zen"].iter().enumerate() {
        let y = top + i * (row + row_gap);
        let (weight, ink, accent, fill) = if i == 0 {
            (600, "#e8eaf2", "#9db8ff", "url(#bun)")
        } else {
            (500, "#b9bfd2", "#b9bfd2", "#4a5273")
        };
        writeln!(svg,r#"<text x="40" y="{}.0" font-size="16" font-weight="{weight}" fill="{ink}">{label}</text>"#, y+row/2+5).unwrap();
        for (j, &value) in data[i].iter().enumerate() {
            let by = y + j * (bar + gap);
            let radius = bar / 2;
            let width = (570. * value / peak).max(8.);
            let opacity = if N == 2 && j == 0 { 0.45 } else { 1. };
            let mut text = value.to_string();
            if value >= 1000. {
                text.insert(text.len() - 3, ',');
            }
            writeln!(svg,r##"<rect x="160" y="{by}" width="570" height="{bar}" rx="{radius}.0" fill="#1d2030"/>
<rect x="160" y="{by}" width="{width:.1}" height="{bar}" rx="{radius}.0" fill="{fill}" opacity="{opacity}"/>
<text x="744" y="{}.0" font-size="15" font-weight="{weight}" fill="{accent}">{text}{unit}</text>"##,by+radius+5).unwrap();
        }
    }
    writeln!(
        svg,
        r##"<text x="40" y="{}" font-size="12.5" fill="#858ca3">{note}</text>
</svg>"##,
        h - 26
    )
    .unwrap();
    svg
}
