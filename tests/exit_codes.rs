//! The built binary, end to end: every exit code of the taxonomy
//! (0 done, 1 the pass failed, 2 usage, 130 interrupted) and what an
//! interrupt leaves behind (nothing: the child process group is killed).
//!
//! GitHub is a fake `gh` script first on PATH; no test touches the network.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

fn bin() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_equilibrium"));
    c.env_remove("GH_TOKEN")
        .env_remove("GITHUB_TOKEN")
        .env_remove("EQUILIBRIUM_CONFIG");
    c
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("equilibrium-exit-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

/// A directory holding an executable `gh` with `body` as its script, and a
/// config naming one repository, its cache inside the directory.
fn world(name: &str, body: &str) -> (PathBuf, PathBuf) {
    let dir = scratch(name);
    let gh = dir.join("gh");
    let mut f = std::fs::File::create(&gh).expect("gh");
    writeln!(f, "#!/bin/sh\n{body}").expect("write gh");
    drop(f);
    std::process::Command::new("chmod")
        .arg("+x")
        .arg(&gh)
        .status()
        .expect("chmod");
    let config = dir.join("equilibrium.toml");
    std::fs::write(
        &config,
        format!(
            "cache = \"{}\"\n\n[[repo]]\ngithub = \"o/r\"\n",
            dir.join("cache").display()
        ),
    )
    .expect("config");
    (dir, config)
}

fn with_path(c: &mut Command, dir: &Path) {
    let path = std::env::var("PATH").unwrap_or_default();
    c.env("PATH", format!("{}:{path}", dir.display()));
}

fn run(c: &mut Command) -> Output {
    c.stdin(Stdio::null()).output().expect("the binary runs")
}

#[test]
fn help_version_and_example_config_exit_0() {
    let help = run(bin().arg("--help"));
    assert_eq!(help.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&help.stdout).contains("equilibrium reconcile"));
    let version = run(bin().arg("--version"));
    assert_eq!(version.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&version.stdout).starts_with("equilibrium "));
    assert_eq!(run(bin().arg("example-config")).status.code(), Some(0));
}

#[test]
fn a_usage_error_exits_2_and_says_why() {
    let out = run(bin().args(["status", "--bogus"]));
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("--bogus"));
    assert_eq!(run(bin().arg("frobnicate")).status.code(), Some(2));
}

#[test]
fn a_missing_or_wrong_configuration_exits_1() {
    let out = run(bin().args(["status", "--config", "/nonexistent/equilibrium.toml"]));
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("/nonexistent/equilibrium.toml"));
    let dir = scratch("badconfig");
    let config = dir.join("equilibrium.toml");
    std::fs::write(&config, "colour = \"blue\"\n[[repo]]\ngithub = \"o/r\"\n").expect("config");
    let bad = run(bin().args(["plan", "--config"]).arg(&config));
    assert_eq!(bad.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&bad.stderr).contains("colour"));
}

#[test]
fn github_refusing_the_token_fails_the_pass_with_exit_1() {
    let (dir, config) = world(
        "auth",
        "printf 'HTTP/2.0 401 Unauthorized\\r\\nContent-Type: application/json\\r\\n\\r\\n{\"message\":\"Bad credentials\"}'\nexit 1",
    );
    let mut c = bin();
    c.args(["status", "--config"]).arg(&config);
    with_path(&mut c, &dir);
    let out = run(&mut c);
    assert_eq!(
        out.status.code(),
        Some(1),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stderr).contains("Bad credentials"));
}

fn alive(pid: &str) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| !s.contains(") Z "))
}

#[test]
fn sigterm_during_a_pass_interrupts_with_130_and_kills_the_child_group() {
    let (dir, config) = world(
        "sigterm",
        &format!(
            "echo $$ > {}/gh.pid\nsleep 30 &\nwait",
            std::env::temp_dir()
                .join(format!("equilibrium-exit-sigterm-{}", std::process::id()))
                .display()
        ),
    );
    let mut c = bin();
    c.args(["watch", "--interval", "1h", "--config"])
        .arg(&config);
    with_path(&mut c, &dir);
    let mut child = c
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn");
    let pid_file = dir.join("gh.pid");
    let started = Instant::now();
    while !pid_file.exists() && started.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(50));
    }
    let gh_pid = std::fs::read_to_string(&pid_file)
        .expect("the fake gh started")
        .trim()
        .to_string();
    // SAFETY: kill(2) on our own child's pid.
    unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
    let status = child.wait().expect("wait");
    assert_eq!(status.code(), Some(130));
    let mut tries = 0;
    while alive(&gh_pid) && tries < 50 {
        std::thread::sleep(Duration::from_millis(100));
        tries += 1;
    }
    assert!(!alive(&gh_pid), "the fake gh outlived the interrupt");
}
