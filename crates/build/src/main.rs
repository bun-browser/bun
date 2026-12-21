//! `cargo bun -wMCP --target release --feature MCP-server`.
//! Cargo's own --target takes a triple, so the public spelling is translated here.
use std::{env, process::Command};

fn translate<'a>(args: impl IntoIterator<Item = &'a str>) -> Result<Vec<&'a str>, &'static str> {
    let mut args = args.into_iter();
    let mut cargo = vec!["build", "--locked", "-p", "bun-browser"];
    let mut mcp = false;
    while let Some(arg) = args.next() {
        match arg {
            "-wMCP" => mcp = true,
            "--feature" if args.next() == Some("MCP-server") => mcp = true,
            "--target" => match args.next() {
                Some("release") => cargo.push("--release"),
                Some("debug") => {}
                _ => return Err("--target expects release or debug; use --triple for the platform"),
            },
            "--triple" => cargo.extend(["--target", args.next().ok_or("missing --triple value")?]),
            _ => return Err("usage: cargo bun [-wMCP] [--target release|debug] [--feature MCP-server] [--triple TRIPLE]"),
        }
    }
    if mcp {
        cargo.extend(["--features", "MCP-server"]);
    }
    Ok(cargo)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    let status = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .args(translate(args.iter().map(String::as_str))?)
        .status()?;
    if !status.success() {
        std::process::exit(status.code().unwrap_or(1));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requested_spelling_builds_release_with_both_transports() {
        let args = ["-wMCP", "--target", "release", "--feature", "MCP-server"];
        assert_eq!(
            translate(args).unwrap(),
            [
                "build",
                "--locked",
                "-p",
                "bun-browser",
                "--release",
                "--features",
                "MCP-server"
            ]
        );
    }

    #[test]
    fn invalid_switches_do_not_enable_automation() {
        assert!(translate(["--feature", "anything"]).is_err());
        assert!(translate(["--target"]).is_err());
        assert_eq!(
            translate([]).unwrap(),
            ["build", "--locked", "-p", "bun-browser"]
        );
    }
}
