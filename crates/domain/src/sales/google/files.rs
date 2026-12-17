//! The files an email template can carry (17 Dec 2026): a PDF such as the brochure, office
//! documents and pictures. Sent from the rep's own Gmail, so Gmail's limit decides the sizes.
//!
//! Gmail takes 25 MB in one email, and a file grows by a third on the way (MIME base64 with
//! line breaks). A template's files together stay under [`TEMPLATE_MAX_BYTES`] (17 MiB, about
//! 24.4 MB once encoded), one file under [`FILE_MAX_BYTES`]; a whole message is checked against
//! [`MESSAGE_MAX_BYTES`] before it goes.

/// One file (the brochure's old limit).
pub const FILE_MAX_BYTES: usize = 15 * 1024 * 1024;
/// All of one template's files together (review of 17 Dec: 18 MiB was about 25.8 MB encoded).
pub const TEMPLATE_MAX_BYTES: i64 = 17 * 1024 * 1024;
/// The largest whole message sent (headers, text and the encoded files): Gmail's 25 MB.
pub const MESSAGE_MAX_BYTES: usize = 25_000_000;
/// Files on one template.
pub const TEMPLATE_MAX_FILES: usize = 10;

/// What a file may be: its extension, the type it is sent as, and how its first bytes start.
struct Allowed {
    ext: &'static str,
    content_type: &'static str,
    magic: Magic,
}

#[derive(Clone, Copy)]
enum Magic {
    Pdf,
    /// The Office Open XML documents are zip files.
    Zip,
    /// The older Office documents (compound file).
    Ole,
    Png,
    Jpeg,
    Gif,
    Webp,
}

impl Magic {
    fn matches(self, b: &[u8]) -> bool {
        match self {
            Magic::Pdf => b.starts_with(b"%PDF-"),
            Magic::Zip => b.starts_with(b"PK\x03\x04"),
            Magic::Ole => b.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]),
            Magic::Png => b.starts_with(b"\x89PNG\r\n\x1a\n"),
            Magic::Jpeg => b.starts_with(&[0xFF, 0xD8, 0xFF]),
            Magic::Gif => b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a"),
            Magic::Webp => b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP",
        }
    }
}

const ALLOWED: &[Allowed] = &[
    Allowed {
        ext: "pdf",
        content_type: "application/pdf",
        magic: Magic::Pdf,
    },
    Allowed {
        ext: "docx",
        content_type: "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        magic: Magic::Zip,
    },
    Allowed {
        ext: "xlsx",
        content_type: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        magic: Magic::Zip,
    },
    Allowed {
        ext: "pptx",
        content_type: "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        magic: Magic::Zip,
    },
    Allowed {
        ext: "doc",
        content_type: "application/msword",
        magic: Magic::Ole,
    },
    Allowed {
        ext: "xls",
        content_type: "application/vnd.ms-excel",
        magic: Magic::Ole,
    },
    Allowed {
        ext: "ppt",
        content_type: "application/vnd.ms-powerpoint",
        magic: Magic::Ole,
    },
    Allowed {
        ext: "png",
        content_type: "image/png",
        magic: Magic::Png,
    },
    Allowed {
        ext: "jpg",
        content_type: "image/jpeg",
        magic: Magic::Jpeg,
    },
    Allowed {
        ext: "jpeg",
        content_type: "image/jpeg",
        magic: Magic::Jpeg,
    },
    Allowed {
        ext: "gif",
        content_type: "image/gif",
        magic: Magic::Gif,
    },
    Allowed {
        ext: "webp",
        content_type: "image/webp",
        magic: Magic::Webp,
    },
];

/// A file name as stored and sent: no control characters, slashes or quotes, at most 120
/// characters, never empty (`file`).
pub fn clean_name(raw: &str) -> String {
    let name: String = raw
        .chars()
        .filter(|c| !c.is_control() && !"/\\\"".contains(*c))
        .collect::<String>()
        .trim()
        .chars()
        .take(120)
        .collect();
    if name.is_empty() { "file".into() } else { name }
}

/// The type a file is sent as, when its name's extension is one we take and its first bytes
/// are what that extension promises; `None` otherwise. The browser's own type is not trusted.
pub fn content_type_of(file_name: &str, bytes: &[u8]) -> Option<&'static str> {
    let ext = file_name.rsplit_once('.')?.1.to_ascii_lowercase();
    let a = ALLOWED.iter().find(|a| a.ext == ext)?;
    a.magic.matches(bytes).then_some(a.content_type)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pdf_is_taken_by_its_name_and_its_first_bytes() {
        assert_eq!(
            content_type_of("Brochure.PDF", b"%PDF-1.4 x"),
            Some("application/pdf")
        );
        // A PDF name on something else, or no extension, is refused.
        assert_eq!(content_type_of("Brochure.pdf", b"<html>"), None);
        assert_eq!(content_type_of("Brochure", b"%PDF-1.4"), None);
    }

    #[test]
    fn office_files_and_pictures_are_taken() {
        assert_eq!(
            content_type_of("deck.pptx", b"PK\x03\x04rest"),
            Some("application/vnd.openxmlformats-officedocument.presentationml.presentation")
        );
        assert_eq!(
            content_type_of(
                "old.doc",
                &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1, 0]
            ),
            Some("application/msword")
        );
        assert_eq!(
            content_type_of("shot.jpg", &[0xFF, 0xD8, 0xFF, 0xE0]),
            Some("image/jpeg")
        );
        assert_eq!(
            content_type_of("a.webp", b"RIFF\0\0\0\0WEBPVP8 "),
            Some("image/webp")
        );
        assert_eq!(
            content_type_of("a.png", b"\x89PNG\r\n\x1a\n"),
            Some("image/png")
        );
    }

    #[test]
    fn other_files_are_refused() {
        assert_eq!(content_type_of("run.exe", b"MZ"), None);
        assert_eq!(content_type_of("pack.zip", b"PK\x03\x04"), None);
        assert_eq!(content_type_of("deck.pptx", b"%PDF-"), None);
    }

    #[test]
    fn names_are_cleaned() {
        assert_eq!(clean_name("  a/b\\c\"d.pdf "), "abcd.pdf");
        assert_eq!(clean_name("\u{7}"), "file");
        assert_eq!(clean_name(&"x".repeat(200)).chars().count(), 120);
    }
}
