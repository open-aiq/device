//! What follows `ERROR:` in a failure reply. Each variant's doc comment says
//! when the device sends it; [`ErrorCode::ALL`] lists every one.

use core::fmt::{self, Display};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ErrorCode {
    /// `SCAN` couldn't list networks. Sent between `SCAN_BEGIN` and `SCAN_END`.
    Scan,
    /// `READ` came before the first sample.
    NoReading,
    /// `CLEAR` couldn't wipe the stored config.
    Storage,
    /// More than 512 bytes arrived without a newline. The buffer is cleared.
    CommandTooLong,
    /// The line isn't valid UTF-8. Lines around it still run.
    InvalidUtf8,
    /// `LAT:` wasn't a latitude.
    InvalidLat,
    /// `LON:` wasn't a longitude.
    InvalidLon,
    /// The line isn't a command. Its text is dropped, so a secret is never
    /// echoed.
    UnknownCommand,
}

impl ErrorCode {
    /// Every code, in the order above.
    pub const ALL: [Self; 8] = [
        Self::Scan,
        Self::NoReading,
        Self::Storage,
        Self::CommandTooLong,
        Self::InvalidUtf8,
        Self::InvalidLat,
        Self::InvalidLon,
        Self::UnknownCommand,
    ];

    /// The text after `ERROR:`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Scan => "SCAN",
            Self::NoReading => "NO_READING",
            Self::Storage => "STORAGE",
            Self::CommandTooLong => "COMMAND_TOO_LONG",
            Self::InvalidUtf8 => "INVALID_UTF8",
            Self::InvalidLat => "INVALID_LAT",
            Self::InvalidLon => "INVALID_LON",
            Self::UnknownCommand => "UNKNOWN_COMMAND",
        }
    }
}

impl Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
