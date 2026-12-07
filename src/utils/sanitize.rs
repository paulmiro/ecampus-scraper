use std::path::Path;

/// Turns an item name from eCampus into a valid file name.
pub fn sanitize_name(name: String) -> String {
    // decode first, so that encoded forbidden characters are replaced as well
    let name = html_escape::decode_html_entities(&name);

    let name: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c => c,
        })
        .collect();

    // trailing dots and spaces are not allowed in Windows file names
    name.trim().trim_end_matches(['.', ' ']).to_string()
}

pub fn remove_extension(filename: &str) -> &str {
    Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(filename)
}

#[cfg(test)]
mod tests {
    use super::sanitize_name;

    #[test]
    fn replaces_forbidden_characters_after_decoding() {
        assert_eq!(sanitize_name("a&#47;b &quot;c&quot;".into()), "a-b -c-");
        assert_eq!(sanitize_name("Q&amp;A: 1/2".into()), "Q&A- 1-2");
    }

    #[test]
    fn trims_whitespace_and_trailing_dots() {
        assert_eq!(sanitize_name("  Kapitel 1...  ".into()), "Kapitel 1");
        assert_eq!(
            sanitize_name("Chapter 1... Introduction".into()),
            "Chapter 1... Introduction"
        );
    }
}
