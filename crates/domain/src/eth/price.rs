use std::{fmt, str::FromStr};

use alloy_primitives::{U256, U512};

use crate::eth::EthAddress;

pub const VALUE_DECIMALS: u32 = 6;
pub const PRICE_BUCKET_SECS: u64 = 300;
pub const DAY_SECS: u64 = 86_400;

const SCALE: u32 = 24;
const HEADROOM: u32 = 12;
const MAX_EXPONENT: i32 = 60;
const MAX_TOKEN_DECIMALS: u8 = 36;

fn ten(power: u32) -> U256 {
    U256::from(10u8).pow(U256::from(power))
}

fn narrow(value: U512) -> Option<U256> {
    let limbs = value.as_limbs();
    if limbs[4..].iter().any(|limb| *limb != 0) {
        return None;
    }
    Some(U256::from_limbs([limbs[0], limbs[1], limbs[2], limbs[3]]))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct Fixed(U256);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FixedParseError(String);

impl fmt::Display for FixedParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} is not a non-negative decimal number", self.0)
    }
}

impl std::error::Error for FixedParseError {}

impl Fixed {
    pub fn one() -> Self {
        Self(ten(SCALE))
    }

    pub fn is_zero(self) -> bool {
        self.0.is_zero()
    }

    pub fn bps(self) -> u16 {
        let bps = self.0 / ten(SCALE - 4);
        u16::try_from(bps.min(U256::from(10_000u16))).unwrap_or(10_000)
    }

    pub fn ratio(self, divisor: Self) -> Option<Self> {
        if divisor.0.is_zero() {
            return None;
        }
        let scaled: U512 = self.0.widening_mul(ten(SCALE));
        narrow(scaled / U512::from(divisor.0)).map(Self)
    }
}

impl FromStr for Fixed {
    type Err = FixedParseError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        let bad = || FixedParseError(raw.chars().take(40).collect());
        let text = raw.trim();
        let (mantissa, exponent) = match text.split_once(['e', 'E']) {
            Some((mantissa, exponent)) => (mantissa, exponent.parse::<i32>().map_err(|_| bad())?),
            None => (text, 0),
        };
        if exponent.abs() > MAX_EXPONENT {
            return Err(bad());
        }
        let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        let digits: String = whole.chars().chain(fraction.chars()).collect();
        if digits.is_empty() || digits.len() > 70 || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(bad());
        }
        let value = U256::from_str_radix(&digits, 10).map_err(|_| bad())?;
        let fraction = i32::try_from(fraction.len()).map_err(|_| bad())?;
        let shift = SCALE as i32 + exponent - fraction;
        let power = shift.unsigned_abs();
        if shift >= 0 {
            if value.is_zero() {
                return Ok(Self(value));
            }
            if power > 77 {
                return Err(bad());
            }
            value.checked_mul(ten(power)).map(Self).ok_or_else(bad)
        } else if power > 77 {
            Ok(Self(U256::ZERO))
        } else {
            Ok(Self(value / ten(power)))
        }
    }
}

impl fmt::Display for Fixed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&decimal(self.0, SCALE))
    }
}

pub fn decimal(value: U256, places: u32) -> String {
    let base = ten(places);
    let fraction = format!("{:0>1$}", (value % base).to_string(), places as usize);
    let fraction = fraction.trim_end_matches('0');
    if fraction.is_empty() {
        (value / base).to_string()
    } else {
        format!("{}.{fraction}", value / base)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct Currency([u8; 3]);

impl Currency {
    pub const USD: Self = Self(*b"USD");

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0).unwrap_or("???")
    }
}

impl FromStr for Currency {
    type Err = String;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        let code = raw.trim().to_ascii_uppercase();
        <[u8; 3]>::try_from(code.as_bytes())
            .ok()
            .filter(|code| code.iter().all(u8::is_ascii_uppercase))
            .map(Self)
            .ok_or_else(|| "a currency is three latin letters, such as CHF".to_owned())
    }
}

impl fmt::Display for Currency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum PricedAsset {
    Native,
    Token(EthAddress),
    Issued(String),
}

impl fmt::Display for PricedAsset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Native => f.write_str("native"),
            Self::Token(token) => write!(f, "{token}"),
            Self::Issued(id) => write!(f, "asset:{id}"),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct PricePoint {
    pub asset: PricedAsset,
    pub bucket: u64,
}

impl PricePoint {
    pub fn new(asset: PricedAsset, timestamp: u64) -> Self {
        Self {
            asset,
            bucket: timestamp - timestamp % PRICE_BUCKET_SECS,
        }
    }

    pub fn middle(&self) -> u64 {
        self.bucket.saturating_add(PRICE_BUCKET_SECS / 2)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UsdPrice {
    pub usd: Fixed,
    pub at: u64,
    pub confidence_bps: Option<u16>,
    pub source: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FxRate {
    pub day: u32,
    pub per_usd: Fixed,
    pub published: u32,
    pub source: String,
}

pub fn day_of(timestamp: u64) -> u32 {
    u32::try_from(timestamp / DAY_SECS).unwrap_or(u32::MAX)
}

pub fn appraise(amount: U256, decimals: u8, usd: Fixed, per_usd: Fixed) -> Option<U256> {
    if decimals > MAX_TOKEN_DECIMALS {
        return None;
    }
    let dollars: U512 = amount.widening_mul(usd.0);
    let dollars = narrow(dollars / U512::from(ten(SCALE - HEADROOM)))?;
    let money: U512 = dollars.widening_mul(per_usd.0);
    let divisor =
        U512::from(ten(SCALE)) * U512::from(ten(u32::from(decimals) + HEADROOM - VALUE_DECIMALS));
    let half = divisor >> 1;
    narrow(money.checked_add(half)? / divisor)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixed(raw: &str) -> Fixed {
        raw.parse().unwrap()
    }

    #[test]
    fn decimals_are_read_without_floats() {
        assert_eq!(
            fixed("0.9996080155566088").to_string(),
            "0.9996080155566088"
        );
        assert_eq!(fixed("3.5e-9").to_string(), "0.0000000035");
        assert_eq!(fixed("1.2E3").to_string(), "1200");
        assert_eq!(fixed("0").to_string(), "0");
        assert_eq!(fixed("0e60"), fixed("0"));
        assert_eq!(fixed("1e-60"), fixed("0"));
    }

    #[test]
    fn what_is_not_a_number_is_refused() {
        for raw in ["", "-1", "NaN", "1.2.3", "1e", "1e999", "0x10", ".", "1e60"] {
            assert!(raw.parse::<Fixed>().is_err(), "{raw}");
        }
    }

    #[test]
    fn a_stablecoin_is_valued_by_its_real_price() {
        let value = appraise(
            U256::from(1_000_000_000u64),
            6,
            fixed("0.9996"),
            Fixed::one(),
        );

        assert_eq!(value, Some(U256::from(999_600_000u64)));
    }

    #[test]
    fn a_rate_turns_dollars_into_francs() {
        let ether = U256::from(2u8) * ten(18);
        let value = appraise(ether, 18, fixed("3875.5"), fixed("0.8")).unwrap();

        assert_eq!(decimal(value, VALUE_DECIMALS), "6200.8");
    }

    #[test]
    fn an_indivisible_token_keeps_its_cents() {
        let value = appraise(U256::from(3u8), 0, fixed("0.5"), Fixed::one()).unwrap();

        assert_eq!(decimal(value, VALUE_DECIMALS), "1.5");
    }

    #[test]
    fn an_absurd_amount_is_not_valued() {
        assert_eq!(appraise(U256::MAX, 0, fixed("1000000"), Fixed::one()), None);
        assert_eq!(
            appraise(U256::from(1u8), 255, Fixed::one(), Fixed::one()),
            None
        );
    }

    #[test]
    fn a_ratio_crosses_two_rates() {
        assert_eq!(fixed("0.93").ratio(fixed("1.24")).unwrap(), fixed("0.75"));
        assert_eq!(fixed("1").ratio(fixed("0")), None);
    }

    #[test]
    fn a_currency_is_three_letters() {
        assert_eq!("chf".parse::<Currency>().unwrap().as_str(), "CHF");
        assert!("EURO".parse::<Currency>().is_err());
        assert!("U$D".parse::<Currency>().is_err());
    }

    #[test]
    fn nearby_moments_share_a_price() {
        let first = PricePoint::new(PricedAsset::Native, 1_762_000_201);
        let second = PricePoint::new(PricedAsset::Native, 1_762_000_499);

        assert_eq!(first, second);
        assert_eq!(first.bucket % PRICE_BUCKET_SECS, 0);
    }
}
