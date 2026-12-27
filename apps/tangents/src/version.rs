//! tangents' own version: `v0.79.<build>`. The `0.79` is set here and goes with the workspace's
//! version (`0.79.0` in the root `Cargo.toml`: the bundles, the plugins, `tangents --version`);
//! the build is the commit count at compile time (see `build.rs`: the short hash of a shallow
//! checkout, `dev` without git).

/// The release this build is part of.
pub const RELEASE: &str = "0.79";

/// "v0.79.412": shown on the welcome screen and in settings, about.
pub fn version_string() -> String {
    format!("v{RELEASE}.{}", env!("TANGENTS_BUILD"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_version_is_the_release_and_a_build() {
        let v = super::version_string();
        let ok = v.strip_prefix("v0.79.").is_some_and(|b| !b.is_empty() && b.chars().all(|c| c.is_ascii_digit() || c.is_ascii_lowercase()));
        assert!(ok, "{v}");
        assert!(env!("CARGO_PKG_VERSION").starts_with(&format!("{}.", super::RELEASE)), "the workspace's version goes with it");
    }
}
