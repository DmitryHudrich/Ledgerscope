use std::{fmt, str::FromStr};

macro_rules! kind {
    ($name:ident, $what:literal, { $($variant:ident => $text:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $name {
            $($variant),+
        }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text),+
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
                    $($text => Ok(Self::$variant),)+
                    other => Err(format!("{other} is not a {}", $what)),
                }
            }
        }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_str())
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let raw = String::deserialize(deserializer)?;
                raw.parse().map_err(serde::de::Error::custom)
            }
        }

        impl $crate::registry::kinds::Names for $name {
            fn names() -> Vec<&'static str> {
                Self::ALL.iter().map(|kind| kind.as_str()).collect()
            }
        }
    };
}

pub trait Names {
    fn names() -> Vec<&'static str>;
}

kind!(Risk, "risk level", {
    None => "none",
    Low => "low",
    Medium => "medium",
    High => "high",
    Severe => "severe",
});

kind!(EntityKind, "entity kind", {
    Organization => "organization",
    Person => "person",
    Protocol => "protocol",
    UnknownActor => "unknown_actor",
});

kind!(AddressRole, "address role", {
    Deposit => "deposit",
    HotWallet => "hot_wallet",
    ColdWallet => "cold_wallet",
    Sweeper => "sweeper",
    Withdrawal => "withdrawal",
    Contract => "contract",
    Personal => "personal",
    Unknown => "unknown",
});

kind!(Heuristic, "clustering heuristic", {
    CommonInputOwnership => "common_input_ownership",
    ChangeDetection => "change_detection",
    DepositPattern => "deposit_pattern",
    CommonFunder => "common_funder",
    CommonDeployer => "common_deployer",
    Behavioral => "behavioral",
    Manual => "manual",
});

kind!(Method, "attribution method", {
    DirectTestTx => "direct_test_tx",
    Partner => "partner",
    LawEnforcement => "law_enforcement",
    Osint => "osint",
    SanctionsList => "sanctions_list",
    Heuristic => "heuristic",
    Manual => "manual",
});

kind!(OperationKind, "registry operation", {
    ClusterCreate => "cluster_create",
    ClusterAdd => "cluster_add",
    ClusterMerge => "cluster_merge",
    ClusterSplit => "cluster_split",
    AttributionCreate => "attribution_create",
    AttributionRetire => "attribution_retire",
    Revert => "revert",
});

kind!(FieldKind, "field kind", {
    Text => "text",
    Url => "url",
    Email => "email",
    Phone => "phone",
    Handle => "handle",
    Date => "date",
    Country => "country",
    Choice => "enum",
});

kind!(RelationKind, "relation kind", {
    MemberOf => "member_of",
    FounderOf => "founder_of",
    OwnerOf => "owner_of",
    Controls => "controls",
    AliasOf => "alias_of",
    SameAs => "same_as",
    AssociatedWith => "associated_with",
});

kind!(ClaimKind, "claim kind", {
    Attribution => "attribution",
    Fact => "fact",
    Relation => "relation",
});

kind!(ClaimStatus, "claim status", {
    Pending => "pending",
    Accepted => "accepted",
    Rejected => "rejected",
});

kind!(KeyScope, "api key scope", {
    Read => "read",
    Write => "write",
});

impl Heuristic {
    pub fn utxo_only(self) -> bool {
        matches!(self, Self::CommonInputOwnership | Self::ChangeDetection)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_survives_its_name() {
        for risk in Risk::ALL {
            assert_eq!(risk.as_str().parse::<Risk>(), Ok(*risk));
        }
        for kind in FieldKind::ALL {
            assert_eq!(kind.as_str().parse::<FieldKind>(), Ok(*kind));
        }
        for heuristic in Heuristic::ALL {
            assert_eq!(heuristic.as_str().parse::<Heuristic>(), Ok(*heuristic));
        }
        assert!("propagation".parse::<Method>().is_err());
    }

    #[test]
    fn risk_levels_order_from_none_to_severe() {
        assert!(Risk::None < Risk::Low);
        assert!(Risk::High < Risk::Severe);
    }
}
