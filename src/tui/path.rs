use std::path::PathBuf;

/// Turns text a terminal produced for a dropped or pasted file into a path.
///
/// Handles `'quoted'` and `"quoted"` paths, backslash-escaped spaces, `file://` URIs with
/// percent-encoding, and a leading `~`.
pub fn parse(input: &str) -> Option<PathBuf> {
    let line = input.lines().map(str::trim).find(|l| !l.is_empty())?;
    let unquoted = ['\'', '"']
        .iter()
        .find_map(|&q| line.strip_prefix(q).and_then(|l| l.strip_suffix(q)))
        .map_or_else(
            || if cfg!(windows) { line.to_owned() } else { unescape(line) },
            str::to_owned,
        );
    let text = match unquoted.strip_prefix("file://") {
        Some(uri) => percent_decode(uri.trim_start_matches("localhost")),
        None => unquoted,
    };
    Some(expand_home(&text))
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.extend(chars.next()),
            c => out.push(c),
        }
    }
    out
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok());
        match (bytes[i], hex.and_then(|h| u8::from_str_radix(h, 16).ok())) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
            }
            (byte, _) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn expand_home(s: &str) -> PathBuf {
    match (s.strip_prefix('~'), std::env::home_dir()) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with('/') => {
            home.join(rest.trim_start_matches('/'))
        }
        _ => PathBuf::from(s),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_and_quoted() {
        assert_eq!(parse("/a/b.mp3\n"), Some("/a/b.mp3".into()));
        assert_eq!(parse("'/a/my song.mp3' "), Some("/a/my song.mp3".into()));
        assert_eq!(parse("\"/a/my song.mp3\""), Some("/a/my song.mp3".into()));
    }

    #[test]
    #[cfg(not(windows))]
    fn escaped_spaces() {
        assert_eq!(parse(r"/a/Swim\ Good.mp3"), Some("/a/Swim Good.mp3".into()));
    }

    #[test]
    fn file_uri() {
        assert_eq!(parse("file:///a/Swim%20Good.mp3"), Some("/a/Swim Good.mp3".into()));
        assert_eq!(parse("file://localhost/x.wav"), Some("/x.wav".into()));
    }

    #[test]
    fn home_directory() {
        let home = std::env::home_dir().unwrap();
        assert_eq!(parse("~/x.mp3"), Some(home.join("x.mp3")));
        assert_eq!(parse("~user/x.mp3"), Some("~user/x.mp3".into()));
    }

    #[test]
    fn empty_is_none() {
        assert_eq!(parse("  \n "), None);
    }
}
