//! tangents' own version: `v0.76.<build>`. The `0.76` is set here (the workspace's version is
//! upstream's); the build is the commit count at compile time (see `build.rs`: the short hash
//! of a shallow checkout, `dev` without git).

/// The release this build is part of.
pub const RELEASE: &str = "0.76";

/// "v0.76.412": shown on the welcome screen and in settings, about.
pub fn version_string() -> String {
    format!("v{RELEASE}.{}", env!("TANGENTS_BUILD"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_version_is_the_release_and_a_build() {
        let v = super::version_string();
        let ok = v.strip_prefix("v0.76.").is_some_and(|b| !b.is_empty() && b.chars().all(|c| c.is_ascii_digit() || c.is_ascii_lowercase()));
        assert!(ok, "{v}");
    }
}
