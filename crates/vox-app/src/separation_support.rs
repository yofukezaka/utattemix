//! ボーカルの分離に対応する Windows (f226)。

use crate::os_features::WindowsVersion;

/// 押せない理由。
pub const UNSUPPORTED_WINDOWS: &str = "Windows 11 か Windows 10（22H2）で使えます";

/// 対応する Windows の、メジャー番号とビルド番号の下限。 19045 は Windows 10 の 22H2。
const MIN_MAJOR: u32 = 10;
const MIN_BUILD: u32 = 19045;

/// `version` の Windows が分離に対応するか。 版を得られないときは、対応するとみなす。
pub fn supports_separation(version: Option<WindowsVersion>) -> bool {
    version.is_none_or(|version| version.major >= MIN_MAJOR && version.build >= MIN_BUILD)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t14_support_follows_the_major_and_the_build() {
        let version = |major, build| {
            Some(WindowsVersion {
                major,
                minor: 0,
                build,
            })
        };
        for (version, expected) in [
            (version(10, 19045), true),
            (version(10, 19044), false),
            (version(9, 19045), false),
            (version(10, 22000), true),
            (version(11, 19045), true),
            (None, true),
        ] {
            assert_eq!(supports_separation(version), expected, "{version:?}");
        }
    }
}
