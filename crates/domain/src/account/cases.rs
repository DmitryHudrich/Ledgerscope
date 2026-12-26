use std::{fmt, str::FromStr};

macro_rules! words {
    ($name:ident, $what:literal, $($variant:ident => $word:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name {
            $($variant),+
        }

        impl $name {
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $word),+
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl FromStr for $name {
            type Err = String;

            fn from_str(raw: &str) -> Result<Self, Self::Err> {
                match raw {
                    $($word => Ok(Self::$variant),)+
                    other => Err(format!(concat!("{} is not a ", $what), other)),
                }
            }
        }
    };
}

words!(CaseStatus, "case status", New => "new", Active => "active", Paused => "paused", Closed => "closed");
words!(CasePriority, "case priority", Low => "low", Normal => "normal", High => "high");
words!(CheckState, "check state", Open => "open", Resolved => "resolved");
