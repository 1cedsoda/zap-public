use super::{GitRequest, GitUrl, MAX_FILE_BYTES, PackageFiles};
use crate::world::VPath;

#[test]
fn names_that_lead_elsewhere_are_refused() {
    for name in [
        "..", ".", "", "a/b", "..\\x", "c:x", "a\nb", "nul", "COM1.txt", "end.", "end ", "a|b", "/etc",
    ] {
        let error = PackageFiles::join("src", name).unwrap_err();
        assert_eq!(error.code(), "deps.path", "{name:?}");
    }
    for path in ["../x", "a//b", "/x", "a/../../x", "a\\..\\x"] {
        assert_eq!(
            PackageFiles::new().add(path, *b"").unwrap_err().code(),
            "deps.path",
            "{path:?}"
        );
    }
    assert_eq!(PackageFiles::join("src", "a.zap").unwrap(), "src/a.zap");
    assert!(PackageFiles::join(&["d"; 32].join("/"), "a").is_err());
}

#[test]
fn files_that_are_one_on_some_systems_are_refused() {
    let mut files = PackageFiles::new();
    files.add("src/a.zap", *b"1").unwrap();
    files.add("src/b.zap", *b"1").unwrap();
    assert_eq!(files.add("src/A.zap", *b"2").unwrap_err().code(), "deps.case");
    assert_eq!(files.add("SRC/c.zap", *b"2").unwrap_err().code(), "deps.case");
    assert_eq!(
        files.room("big", MAX_FILE_BYTES + 1).unwrap_err().code(),
        "deps.too_large"
    );
}

#[test]
fn the_hash_is_the_one_of_sha256sum() {
    let mut files = PackageFiles::new();
    files.add("zap.toml", *b"").unwrap();
    files.add("src/a.zap", *b"let a = 1\n").unwrap();
    // printf 'let a = 1\n' > src/a.zap; : > zap.toml; sha256sum src/a.zap zap.toml | sha256sum
    assert_eq!(
        files.hash().to_string(),
        "ac331a0cadd307e4e74a16399ad5783f432c229cb0ddbeabb951d091a0400c28"
    );
    let mut other = PackageFiles::new();
    other.add("src/a.zap", *b"let a = 1\n").unwrap();
    other.add("zap.toml", *b"").unwrap();
    assert_eq!(files.hash(), other.hash());
    let below = files.below(&VPath::new("src").unwrap());
    assert_eq!(below.iter().map(|(p, _)| p).collect::<Vec<_>>(), ["a.zap"]);
}

#[test]
fn addresses() {
    let key = |text: &str| GitUrl::parse(text).unwrap().key().to_owned();
    assert_eq!(key("https://GitHub.com/acme/x.git/"), "https://github.com/acme/x");
    assert_eq!(key("https://github.com/acme/x"), "https://github.com/acme/x");
    assert_eq!(key("git@github.com:acme/x.git"), "ssh://git@github.com/acme/x");
    assert_eq!(key("ssh://git@host:2222/acme/x"), "ssh://git@host:2222/acme/x");
    assert_eq!(key("file:///srv/x.git"), "file:///srv/x");
    assert!(GitUrl::parse("file:///srv/x").unwrap().is_local());
    for bad in [
        "http://github.com/acme/x",
        "git://github.com/acme/x",
        "ext::sh -c id",
        "ext::sh/x",
        "https://user:token@github.com/acme/x",
        "https://token@github.com/acme/x",
        "ssh://git:pw@host/x",
        "ssh://-oProxyCommand=id/x",
        "-oProxyCommand=id@host:x",
        "https://host/../x",
        "https://host",
        "file://host/x",
        "../x",
        "/srv/x",
        "https://host/x?y=1",
    ] {
        assert!(GitUrl::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn requests() {
    assert_eq!(GitRequest::rev("4F2C9E1").unwrap().to_string(), "rev 4f2c9e1");
    assert!(GitRequest::rev("v1.4").is_none());
    assert!(GitRequest::rev("4f2c9e").is_none());
    assert_eq!(
        GitRequest::tag("lib/v0.7.2").unwrap().to_string(),
        "tag lib/v0.7.2"
    );
    for bad in ["", "a b", "a:b", "*", "a..b", "-x", "/a", "a/", "x.lock"] {
        assert!(GitRequest::tag(bad).is_none(), "{bad:?}");
    }
}
