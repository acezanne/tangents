//! Windows only: embeds the app icon (`assets/tangents.ico`, drawn by `src/app_icon.rs`) and a
//! little version info into `tangents.exe`, so it shows in Explorer, the taskbar and Alt-Tab.
//!
//! On every other target this does nothing. A missing resource compiler is a warning, not an
//! error: the executable still links, without its icon.

/// Runs `git args` here; its trimmed stdout when it succeeds.
fn git(args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("git").args(args).output().ok()?;
    let s = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (out.status.success() && !s.is_empty()).then_some(s)
}

/// The build number: the commit count; the short hash when the history is shallow (a CI
/// checkout) or the count fails; "dev" without git. Lowercase letters and digits only.
fn build_number() -> String {
    let shallow = git(&["rev-parse", "--is-shallow-repository"]).as_deref() == Some("true");
    let count = if shallow { None } else { git(&["rev-list", "--count", "HEAD"]) };
    count.or_else(|| git(&["rev-parse", "--short", "HEAD"])).filter(|s| s.chars().all(|c| c.is_ascii_digit() || c.is_ascii_lowercase())).unwrap_or_else(|| "dev".into())
}

/// Asks cargo to rerun when the commit changes: `.git/HEAD` and the ref it points to. `.git` may
/// be a file (a worktree): then its `gitdir:` is followed, and the common dir for the ref.
fn watch_head() {
    let Some(dir) = git(&["rev-parse", "--absolute-git-dir"]) else { return };
    let head = format!("{dir}/HEAD");
    println!("cargo:rerun-if-changed={head}");
    let Ok(text) = std::fs::read_to_string(&head) else { return };
    let Some(r) = text.strip_prefix("ref: ").map(str::trim) else { return };
    let common = git(&["rev-parse", "--git-common-dir"]).map(|c| if std::path::Path::new(&c).is_absolute() { c } else { format!("{dir}/{c}") });
    for base in [Some(dir.clone()), common].into_iter().flatten() {
        let path = format!("{base}/{r}");
        if std::path::Path::new(&path).exists() {
            println!("cargo:rerun-if-changed={path}");
        }
    }
}

fn main() {
    println!("cargo:rustc-env=TANGENTS_BUILD={}", build_number());
    watch_head();
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/tangents.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/tangents.ico")
        .set("ProductName", "tangents")
        .set("FileDescription", "tangents")
        .set("OriginalFilename", "tangents.exe")
        .set("InternalName", "tangents");
    if let Err(e) = res.compile() {
        println!("cargo:warning=tangents.exe built without its icon: {e}");
    }
}
