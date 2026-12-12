//! Versions, requirements and the tags they come from.
//!
//! A requirement is written the Cargo way: `"1.2"` is `^1.2` (at least 1.2.0, below
//! 2.0.0), and `~`, `=`, `>=`, `<` and lists of them work as in Cargo. A version is a
//! git tag: `v1.2.3`, or `<prefix>1.2.3` for a package that tags with another prefix.

use semver::{Op, Version, VersionReq};

/// Parses a requirement: `1.2`, `^1.2.3`, `~0.4`, `>=1.1, <1.5`.
pub fn parse_requirement(text: &str) -> Result<VersionReq, String> {
    VersionReq::parse(text.trim()).map_err(|error| error.to_string())
}

/// The versions that are compatible with one another: `1` for every 1.x.y, `0.3` for
/// every 0.3.y, `0.0.4` for 0.0.4 alone (the Cargo reading of 0.x).
pub fn compatibility(version: &Version) -> String {
    match (version.major, version.minor) {
        (0, 0) => format!("0.0.{}", version.patch),
        (0, minor) => format!("0.{minor}"),
        (major, _) => major.to_string(),
    }
}

/// The least version a requirement can mean, as written: `^1.2` -> 1.2.0, `>=0.3.1` ->
/// 0.3.1. `None` when it has no lower bound (`<2`, `*`).
pub fn floor(requirement: &VersionReq) -> Option<Version> {
    requirement
        .comparators
        .iter()
        .filter(|comparator| {
            matches!(
                comparator.op,
                Op::Exact | Op::GreaterEq | Op::Tilde | Op::Caret | Op::Wildcard
            )
        })
        .map(|comparator| {
            let mut version = Version::new(
                comparator.major,
                comparator.minor.unwrap_or(0),
                comparator.patch.unwrap_or(0),
            );
            version.pre = comparator.pre.clone();
            version
        })
        .max()
}

/// The version a tag names, when it has the prefix: `v1.2.3` -> 1.2.3.
pub fn tag_version(tag: &str, prefix: &str) -> Option<Version> {
    Version::parse(tag.strip_prefix(prefix)?).ok()
}

/// The tag of a version.
pub fn version_tag(version: &Version, prefix: &str) -> String {
    format!("{prefix}{version}")
}

/// The least of `versions` that `requirement` allows.
pub fn least_matching<'v>(versions: impl IntoIterator<Item = &'v Version>, requirement: &VersionReq) -> Option<&'v Version> {
    versions.into_iter().filter(|version| requirement.matches(version)).min()
}

/// The greatest of `versions` that `requirement` allows.
pub fn greatest_matching<'v>(versions: impl IntoIterator<Item = &'v Version>, requirement: &VersionReq) -> Option<&'v Version> {
    versions.into_iter().filter(|version| requirement.matches(version)).max()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn requirements_read_the_cargo_way() {
        let requirement = parse_requirement("1.2").unwrap();
        assert!(requirement.matches(&v("1.2.0")));
        assert!(requirement.matches(&v("1.9.3")));
        assert!(!requirement.matches(&v("2.0.0")));
        assert!(!requirement.matches(&v("1.1.9")));
        assert!(parse_requirement("one").is_err());
    }

    #[test]
    fn compatible_versions() {
        assert_eq!(compatibility(&v("1.4.2")), "1");
        assert_eq!(compatibility(&v("0.3.9")), "0.3");
        assert_eq!(compatibility(&v("0.0.4")), "0.0.4");
    }

    #[test]
    fn floors() {
        assert_eq!(floor(&parse_requirement("1.2").unwrap()), Some(v("1.2.0")));
        assert_eq!(floor(&parse_requirement(">=0.3.1, <0.5").unwrap()), Some(v("0.3.1")));
        assert_eq!(floor(&parse_requirement("<2").unwrap()), None);
    }

    #[test]
    fn tags() {
        assert_eq!(tag_version("v1.2.3", "v"), Some(v("1.2.3")));
        assert_eq!(tag_version("std-v0.1.0", "std-v"), Some(v("0.1.0")));
        assert_eq!(tag_version("release-1", "v"), None);
        assert_eq!(version_tag(&v("0.1.0"), "std-v"), "std-v0.1.0");
        let versions = [v("1.0.0"), v("1.2.0"), v("1.3.1"), v("2.0.0")];
        let requirement = parse_requirement("1.1").unwrap();
        assert_eq!(least_matching(&versions, &requirement), Some(&v("1.2.0")));
        assert_eq!(greatest_matching(&versions, &requirement), Some(&v("1.3.1")));
    }
}
