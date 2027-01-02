//! Files come from strangers.

use ferrix_files::{code, container, metadata, picture};
use proptest::prelude::*;

/// The beginnings of the formats that are read.
const BEGIN: [&[u8]; 6] = [
    b"\xff\xd8\xff\xe1\x00\x10Exif\0\0",
    b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR",
    b"RIFF\x40\0\0\0WEBPVP8X\x0a\0\0\0",
    b"GIF89a\x01\0\x01\0",
    b"\0\0\0\x18ftypisom",
    b"",
];

proptest! {
    #[test]
    fn any_file_is_read_or_refused(begin in 0..BEGIN.len(), rest in prop::collection::vec(any::<u8>(), 0..600)) {
        let file = [BEGIN[begin], &rest].concat();
        let _ = metadata::strip(&file);
        let _ = picture::shrink(&file, 64);
        let _ = code::read(&file);
    }

    /// Whoever changes a byte on the way is noticed.
    #[test]
    fn a_changed_file_is_not_opened(content in prop::collection::vec(any::<u8>(), 0..300), place in any::<prop::sample::Index>()) {
        let sealed = container::seal(&content, "a.txt", "text/plain").unwrap();
        let link = sealed.link("https://a.example/f");
        let opened = container::open(sealed.body.clone(), &link).unwrap();
        prop_assert_eq!(&opened.content[..], &content[..]);
        let mut changed = sealed.body.clone();
        let place = place.index(changed.len());
        changed[place] ^= 1;
        prop_assert!(container::open(changed, &link).is_err());
    }

    /// A name from elsewhere must not lead to another directory.
    #[test]
    fn a_clean_name_is_only_a_name(name in "[a-z./\\\\:\u{202e}\0 ]{0,40}") {
        let clean = container::clean_name(&name);
        prop_assert!(!clean.contains(['/', '\\', '\0', '\u{202e}']), "{clean:?}");
        prop_assert!(clean != ".." && clean != ".", "{clean:?}");
    }
}
