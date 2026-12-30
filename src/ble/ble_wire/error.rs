//! What follows `ERROR:` in a failure reply. Each code is one row of the
//! table below: a doc comment saying when the device sends it, the variant,
//! and its wire text. The enum, [`ErrorCode::ALL`] and [`ErrorCode::as_str`]
//! are all generated from that one table, so a new code can't be left out of
//! any of them.

use core::fmt::{self, Display};

macro_rules! error_codes {
    ($( $(#[doc = $doc:literal])* $variant:ident => $wire:literal, )*) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum ErrorCode {
            $( $(#[doc = $doc])* $variant, )*
        }

        impl ErrorCode {
            /// Every code, in table order.
            pub const ALL: &'static [Self] = &[$(Self::$variant,)*];

            /// The text after `ERROR:`.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $wire,)*
                }
            }
        }
    };
}

error_codes! {
    /// `SCAN` couldn't list networks. Sent between `SCAN_BEGIN` and `SCAN_END`.
    Scan => "SCAN",
    /// `READ` came before the first sample.
    NoReading => "NO_READING",
    /// `CLEAR` couldn't wipe the stored config.
    Storage => "STORAGE",
    /// More than 512 bytes arrived without a newline. The buffer is cleared.
    CommandTooLong => "COMMAND_TOO_LONG",
    /// The line isn't valid UTF-8. Lines around it still run.
    InvalidUtf8 => "INVALID_UTF8",
    /// `LAT:` wasn't a latitude.
    InvalidLat => "INVALID_LAT",
    /// `LON:` wasn't a longitude.
    InvalidLon => "INVALID_LON",
    /// `ADDR:` was longer than 200 characters.
    InvalidAddr => "INVALID_ADDR",
    /// `LOCTIME:` wasn't a time in Unix seconds.
    InvalidLocTime => "INVALID_LOCTIME",
    /// The line isn't a command. Its text is dropped, so a secret is never
    /// echoed.
    UnknownCommand => "UNKNOWN_COMMAND",
}

impl Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
