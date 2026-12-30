use std::fmt;

use alloy_primitives::{Address, TxHash, address};

use crate::eth::EthAddress;

pub const ETHEREUM: u64 = 1;
pub const TRON_MAINNET: u64 = 728_126_428;
pub const TRON_SHASTA: u64 = 2_494_104_990;
pub const TRON_NILE: u64 = 3_448_148_188;

const LONGEST_ACCOUNT: usize = 36;
pub const LONGEST_TX_ID: usize = 64;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ChainFamily {
    Evm,
    Tron,
}

impl ChainFamily {
    pub fn of(chain_id: u64) -> Self {
        profile(chain_id).map_or(ChainFamily::Evm, |profile| profile.family)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ChainFamily::Evm => "evm",
            ChainFamily::Tron => "tron",
        }
    }

    pub fn native(self) -> NativeCoin {
        match self {
            ChainFamily::Evm => NativeCoin {
                symbol: "ETH",
                decimals: 18,
            },
            ChainFamily::Tron => NativeCoin {
                symbol: "TRX",
                decimals: 6,
            },
        }
    }

    pub fn show(self, address: &EthAddress) -> String {
        match self {
            ChainFamily::Evm => address.to_string(),
            ChainFamily::Tron => address.tron_base58(),
        }
    }

    pub fn parse(self, raw: &str) -> Result<EthAddress, AddressRefused> {
        let raw = raw.trim();
        let refused = || AddressRefused {
            family: self,
            raw: raw.chars().take(80).collect(),
        };
        let digits = raw.strip_prefix("0x").unwrap_or(raw);
        match self {
            ChainFamily::Evm if digits.len() == 40 => raw.parse().map_err(|_| refused()),
            ChainFamily::Evm => Err(refused()),
            ChainFamily::Tron if raw.starts_with('T') => {
                EthAddress::from_tron_base58(raw).map_err(|_| refused())
            }
            ChainFamily::Tron if digits.is_ascii() => {
                EthAddress::from_tron_hex(digits).map_err(|_| refused())
            }
            ChainFamily::Tron => Err(refused()),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AddressRefused {
    family: ChainFamily,
    raw: String,
}

impl fmt::Display for AddressRefused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} is not an address of the {} family",
            self.raw,
            self.family.as_str()
        )
    }
}

impl std::error::Error for AddressRefused {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NativeCoin {
    pub symbol: &'static str,
    pub decimals: u8,
}

#[derive(Clone, Copy, Debug)]
pub struct ChainProfile {
    pub id: u64,
    pub family: ChainFamily,
    pub name: &'static str,
    pub wrapped: Option<Address>,
    pub traced: bool,
}

const fn evm(id: u64, name: &'static str, wrapped: Option<Address>) -> ChainProfile {
    ChainProfile {
        id,
        family: ChainFamily::Evm,
        name,
        wrapped,
        traced: false,
    }
}

const fn tron(id: u64, name: &'static str, wrapped: Option<Address>) -> ChainProfile {
    ChainProfile {
        id,
        family: ChainFamily::Tron,
        name,
        wrapped,
        traced: false,
    }
}

const ROLLUP_ETHER: Option<Address> = Some(address!("0x4200000000000000000000000000000000000006"));

pub const PROFILES: &[ChainProfile] = &[
    ChainProfile {
        traced: true,
        ..evm(
            ETHEREUM,
            "Ethereum",
            Some(address!("0xc02aaa39b223fe8d0a0e5c4f27ead9083c756cc2")),
        )
    },
    ChainProfile {
        traced: true,
        ..tron(
            TRON_MAINNET,
            "Tron",
            Some(address!("0x891cdb91d149f23b1a45d9c5ca78a88d0cb44c18")),
        )
    },
    tron(TRON_NILE, "Tron Nile", None),
    tron(TRON_SHASTA, "Tron Shasta", None),
    evm(10, "Optimism", ROLLUP_ETHER),
    evm(
        56,
        "BNB Chain",
        Some(address!("0xbb4cdb9cbd36b01bd1cbaebf2de08d9173bc095c")),
    ),
    evm(
        100,
        "Gnosis",
        Some(address!("0xe91d153e0b41518a2ce8dd3d7944fa863463a97d")),
    ),
    evm(
        137,
        "Polygon",
        Some(address!("0x0d500b1d8e8ef31e21c99d1db9a6444d3adf1270")),
    ),
    evm(8_453, "Base", ROLLUP_ETHER),
    evm(
        42_161,
        "Arbitrum One",
        Some(address!("0x82af49447d8a07e3bd95bd0d56f35241523fbab1")),
    ),
    evm(
        43_114,
        "Avalanche",
        Some(address!("0xb31f66aa3c1e785363f0875a1b74e27b85fd66c7")),
    ),
    evm(
        59_144,
        "Linea",
        Some(address!("0xe5d7c2a44ffddf6b295a15c148167daaaf5cf34f")),
    ),
];

pub fn profile(chain_id: u64) -> Option<&'static ChainProfile> {
    PROFILES.iter().find(|profile| profile.id == chain_id)
}

pub fn wrapped_native(chain_id: u64) -> Option<EthAddress> {
    profile(chain_id)?.wrapped.map(EthAddress::from)
}

pub fn caip2(chain_id: u64) -> String {
    match ChainFamily::of(chain_id) {
        ChainFamily::Evm => format!("eip155:{chain_id}"),
        ChainFamily::Tron => format!("tron:0x{chain_id:x}"),
    }
}

pub fn from_caip2(raw: &str) -> Option<u64> {
    let (namespace, reference) = raw.trim().split_once(':')?;
    match namespace {
        "eip155" => reference.parse().ok(),
        "tron" => {
            let id = u64::from_str_radix(reference.strip_prefix("0x")?, 16).ok()?;
            (ChainFamily::of(id) == ChainFamily::Tron).then_some(id)
        }
        _ => None,
    }
}

#[derive(Clone, Copy, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ChainAddress {
    chain: u64,
    length: u8,
    bytes: [u8; LONGEST_ACCOUNT],
}

impl ChainAddress {
    pub fn new(chain: u64, account: &[u8]) -> Option<Self> {
        let mut bytes = [0; LONGEST_ACCOUNT];
        bytes.get_mut(..account.len())?.copy_from_slice(account);
        Some(Self {
            chain,
            length: u8::try_from(account.len()).ok()?,
            bytes,
        })
    }

    pub fn of_eth(chain: u64, address: &EthAddress) -> Self {
        let mut bytes = [0; LONGEST_ACCOUNT];
        bytes[..20].copy_from_slice(address.address().as_slice());
        Self {
            chain,
            length: 20,
            bytes,
        }
    }

    pub fn chain(&self) -> u64 {
        self.chain
    }

    pub fn account(&self) -> &[u8] {
        &self.bytes[..usize::from(self.length)]
    }

    pub fn eth(&self) -> Option<EthAddress> {
        <[u8; 20]>::try_from(self.account())
            .ok()
            .map(EthAddress::from)
    }

    pub fn is_zero(&self) -> bool {
        self.account().iter().all(|byte| *byte == 0)
    }
}

impl fmt::Display for ChainAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.eth() {
            Some(address) => f.write_str(&ChainFamily::of(self.chain).show(&address)),
            None => write!(f, "0x{}", hex::encode(self.account())),
        }
    }
}

impl fmt::Debug for ChainAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{self}", self.chain)
    }
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum AssetKind {
    Native,
    Token(ChainAddress),
    Issued(String),
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ChainAsset {
    pub chain: u64,
    pub kind: AssetKind,
}

impl ChainAsset {
    pub fn native(chain: u64) -> Self {
        Self {
            chain,
            kind: AssetKind::Native,
        }
    }

    pub fn issued(chain: u64, id: impl Into<String>) -> Self {
        Self {
            chain,
            kind: AssetKind::Issued(id.into()),
        }
    }

    pub fn of_eth(chain: u64, token: &EthAddress) -> Self {
        if *token == EthAddress::ZERO {
            return Self::native(chain);
        }
        Self {
            chain,
            kind: AssetKind::Token(ChainAddress::of_eth(chain, token)),
        }
    }
}

#[derive(Clone, Copy, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct TxRef {
    chain: u64,
    length: u8,
    id: [u8; LONGEST_TX_ID],
}

impl TxRef {
    pub fn new(chain: u64, raw: &[u8]) -> Option<Self> {
        let mut id = [0; LONGEST_TX_ID];
        id.get_mut(..raw.len())?.copy_from_slice(raw);
        Some(Self {
            chain,
            length: u8::try_from(raw.len()).ok()?,
            id,
        })
    }

    pub fn of_hash(chain: u64, hash: &TxHash) -> Self {
        let mut id = [0; LONGEST_TX_ID];
        id[..32].copy_from_slice(hash.as_slice());
        Self {
            chain,
            length: 32,
            id,
        }
    }

    pub fn chain(&self) -> u64 {
        self.chain
    }

    pub fn id(&self) -> &[u8] {
        &self.id[..usize::from(self.length)]
    }

    pub fn hash(&self) -> Option<TxHash> {
        <[u8; 32]>::try_from(self.id()).ok().map(TxHash::from)
    }
}

impl fmt::Display for TxRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "0x{}", hex::encode(self.id()))
    }
}

impl fmt::Debug for TxRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{self}", self.chain)
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct CrossingId {
    pub protocol: &'static str,
    pub id: [u8; 32],
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Bucket {
    Account(ChainAddress),
    Output {
        chain: u64,
        tx: [u8; 32],
        index: u32,
    },
    Bridge(CrossingId),
}

impl Bucket {
    pub fn of_eth(chain: u64, address: &EthAddress) -> Self {
        Bucket::Account(ChainAddress::of_eth(chain, address))
    }

    pub fn account(&self) -> Option<&ChainAddress> {
        match self {
            Bucket::Account(address) => Some(address),
            Bucket::Output { .. } | Bucket::Bridge(_) => None,
        }
    }

    pub fn eth(&self) -> Option<EthAddress> {
        self.account()?.eth()
    }

    pub fn is_nowhere(&self) -> bool {
        self.account().is_some_and(ChainAddress::is_zero)
    }

    pub fn is_bridge(&self) -> bool {
        matches!(self, Bucket::Bridge(_))
    }
}

impl fmt::Display for Bucket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Bucket::Account(address) => write!(f, "{address}"),
            Bucket::Output { tx, index, .. } => write!(f, "{}:{index}", hex::encode(tx)),
            Bucket::Bridge(crossing) => {
                write!(f, "{}:0x{}", crossing.protocol, hex::encode(crossing.id))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const USDT: &str = "TR7NHqjeKQxGTCi8q8ZY4pL8otSzgjLj6t";
    const USDT_HEX: &str = "0xa614f803b6fd780986a42c78ec9c7f77e6ded13c";

    #[test]
    fn an_address_is_read_only_in_the_spelling_of_its_chain() {
        let tron = ChainFamily::of(TRON_MAINNET);
        let ethereum = ChainFamily::of(ETHEREUM);

        assert_eq!(tron.parse(USDT).unwrap().to_string(), USDT_HEX);
        assert_eq!(tron.parse(USDT_HEX), tron.parse(USDT));
        assert_eq!(
            tron.parse("41a614f803b6fd780986a42c78ec9c7f77e6ded13c"),
            tron.parse(USDT)
        );
        assert!(ethereum.parse(USDT).is_err());
        assert!(ethereum.parse(USDT_HEX).is_ok());
        assert!(
            ethereum
                .parse("41a614f803b6fd780986a42c78ec9c7f77e6ded13c")
                .is_err()
        );
        assert!(tron.parse("ы".repeat(21).as_str()).is_err());
    }

    #[test]
    fn the_same_account_on_two_chains_is_two_addresses() {
        let account = USDT_HEX.parse().unwrap();
        let ethereum = ChainAddress::of_eth(ETHEREUM, &account);
        let tron = ChainAddress::of_eth(TRON_MAINNET, &account);

        assert_ne!(ethereum, tron);
        assert_eq!(ethereum.account(), tron.account());
        assert_eq!(ethereum.to_string(), USDT_HEX);
        assert_eq!(tron.to_string(), USDT);
        assert_eq!(tron.eth(), Some(account));
    }

    #[test]
    fn accounts_of_other_families_fit() {
        assert!(ChainAddress::new(900, &[7; 32]).unwrap().eth().is_none());
        assert!(ChainAddress::new(901, &[7; 36]).is_some());
        assert!(ChainAddress::new(902, &[7; 37]).is_none());
    }

    #[test]
    fn chain_names_survive_a_round_trip() {
        assert_eq!(caip2(ETHEREUM), "eip155:1");
        assert_eq!(caip2(TRON_MAINNET), "tron:0x2b6653dc");
        for profile in PROFILES {
            assert_eq!(from_caip2(&caip2(profile.id)), Some(profile.id));
        }
        for broken in ["", "1", "eip155:", "tron:1", "tron:0x1", "solana:abc"] {
            assert_eq!(from_caip2(broken), None);
        }
    }

    #[test]
    fn every_chain_is_described_once() {
        let mut ids: Vec<u64> = PROFILES.iter().map(|profile| profile.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), PROFILES.len());
    }
}
