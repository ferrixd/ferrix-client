//! Whatever a server sends, nothing here may fall over it.

use ferrix_irc::message::split_text;
use ferrix_irc::{CaseMapping, Isupport, Message, format, time};
use proptest::prelude::*;

proptest! {
    #[test]
    fn any_bytes_are_a_message_or_an_error(line in prop::collection::vec(any::<u8>(), 0..700)) {
        let _ = Message::parse(&line);
    }

    /// Nearly right lines get further than any bytes do.
    #[test]
    fn what_is_read_is_written_the_same(
        line in "(@[a-z+/;=\\\\:]{0,20} )?(:[a-z!@.]{0,12} )?[A-Z]{1,8}( [^ :\r\n\0][^ \r\n\0]{0,9}){0,5}( :[^\r\n\0]{0,40})?"
    ) {
        if let Ok(message) = Message::parse(line.as_bytes()) {
            let _ = (message.nick().len(), message.last().len());
            if let Ok(again) = message.to_line() {
                let again = Message::parse(again.as_bytes()).unwrap();
                prop_assert_eq!(again.command, message.command);
                prop_assert_eq!(again.params, message.params);
            }
        }
    }

    #[test]
    fn a_split_text_is_whole_and_fits(text in "\\PC{0,300}", max in 4_usize..100) {
        let parts = split_text(&text, max);
        prop_assert!(parts.iter().all(|part| part.len() <= max));
        prop_assert_eq!(parts.concat(), text);
    }

    /// What others write must not become markup of its own.
    #[test]
    fn rich_text_has_only_our_own_tags(text in "[<>&\"'a-z\u{2}\u{3}\u{f}\u{1d}0-9,: /.]{0,80}") {
        let rich = format::to_rich(&text);
        for tag in rich.split('<').skip(1) {
            let name = tag.trim_start_matches('/').split([' ', '>']).next().unwrap_or_default();
            prop_assert!(["b", "i", "u", "s", "a", "span", "font", "code", "br", "tt"].contains(&name), "{}", rich);
        }
        let left = format::to_plain(&text).contains(['\u{2}', '\u{3}', '\u{f}', '\u{1d}']);
        prop_assert!(!left);
    }

    #[test]
    fn folding_twice_changes_nothing(name in ".{0,40}") {
        for mapping in [CaseMapping::Ascii, CaseMapping::Rfc1459, CaseMapping::Rfc1459Strict] {
            let once = mapping.fold(&name);
            prop_assert_eq!(&mapping.fold(&once), &once);
            prop_assert!(mapping.eq(&name, &once));
        }
    }

    #[test]
    fn any_tokens_and_times_are_read(tokens in prop::collection::vec("-?[A-Z]{0,12}=?[^ ]{0,20}", 0..8), at in ".{0,30}") {
        let mut support = Isupport::default();
        support.apply(tokens.iter().map(String::as_str));
        let _ = (support.ranks(), support.casemapping(), support.history_limit(), support.mode_kind('b'));
        let _ = (support.is_channel(&at), support.strip_status(&at).len(), time::parse(&at));
    }
}
