//! Release tag parsing and ordering shared by the release, channel and alias commands.

use semver::Version;

use crate::Error;

/// A release tag and its parsed identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseTag {
    /// The full tag, including `v`.
    pub text: String,
    /// Parsed semantic version.
    pub version: Version,
}

impl ReleaseTag {
    /// Parses `v<SemVer>`.
    pub fn parse(text: &str) -> Result<Self, Error> {
        let version = text
            .strip_prefix('v')
            .ok_or_else(|| Error::InvalidTag(text.to_owned()))?;
        let version = Version::parse(version).map_err(|_| Error::InvalidTag(text.to_owned()))?;
        Ok(Self {
            text: text.to_owned(),
            version,
        })
    }

    /// Whether this is a prerelease.
    #[must_use]
    pub fn is_prerelease(&self) -> bool {
        !self.version.pre.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::ReleaseTag;

    #[test]
    fn parses_stable_and_prerelease_tags() {
        assert_eq!(
            ReleaseTag::parse("v1.2.3")
                .expect("stable")
                .version
                .to_string(),
            "1.2.3"
        );
        assert!(
            ReleaseTag::parse("v1.2.3-beta.2")
                .expect("beta")
                .is_prerelease()
        );
        assert!(ReleaseTag::parse("1.2.3").is_err());
        assert!(ReleaseTag::parse("v1.2").is_err());
    }
}
