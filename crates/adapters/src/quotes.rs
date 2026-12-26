pub mod cbr;
pub mod coingecko;
pub mod ecb;
pub mod llama;

use std::{io, time::Duration};

use domain::eth::{Fixed, PricePoint, PricedAsset};
use reqwest::{RequestBuilder, StatusCode};
use serde_json::value::RawValue;
use time::Date;

pub use cbr::CbrRates;
pub use coingecko::CoinGeckoPrices;
pub use ecb::EcbRates;
pub use llama::LlamaPrices;

const EPOCH_JULIAN_DAY: i32 = 2_440_588;
const ATTEMPTS: u32 = 3;
const TIMEOUT: Duration = Duration::from_secs(20);
const MAX_ANSWER_BYTES: usize = 32 * 1024 * 1024;

struct Market {
    chain_id: u64,
    llama: &'static str,
    native: &'static str,
    gecko: &'static str,
}

const fn market(
    chain_id: u64,
    llama: &'static str,
    native: &'static str,
    gecko: &'static str,
) -> Market {
    Market {
        chain_id,
        llama,
        native,
        gecko,
    }
}

const MARKETS: &[Market] = &[
    market(1, "ethereum", "ethereum", "ethereum"),
    market(10, "optimism", "ethereum", "optimistic-ethereum"),
    market(56, "bsc", "binancecoin", "binance-smart-chain"),
    market(100, "xdai", "xdai", "xdai"),
    market(130, "unichain", "ethereum", "unichain"),
    market(137, "polygon", "polygon-ecosystem-token", "polygon-pos"),
    market(204, "op_bnb", "binancecoin", "opbnb"),
    market(324, "era", "ethereum", "zksync"),
    market(480, "wc", "ethereum", "world-chain"),
    market(1088, "metis", "metis-token", "metis-andromeda"),
    market(1101, "polygon_zkevm", "ethereum", "polygon-zkevm"),
    market(1135, "lisk", "ethereum", "lisk"),
    market(1868, "soneium", "ethereum", "soneium"),
    market(2741, "abstract", "ethereum", "abstract"),
    market(5000, "mantle", "mantle", "mantle"),
    market(8453, "base", "ethereum", "base"),
    market(34443, "mode", "ethereum", "mode"),
    market(42161, "arbitrum", "ethereum", "arbitrum-one"),
    market(42170, "arbitrum_nova", "ethereum", "arbitrum-nova"),
    market(43114, "avax", "avalanche-2", "avalanche"),
    market(57073, "ink", "ethereum", "ink"),
    market(59144, "linea", "ethereum", "linea"),
    market(60808, "bob", "ethereum", "bob-network"),
    market(81457, "blast", "ethereum", "blast"),
    market(167000, "taiko", "ethereum", "taiko"),
    market(534352, "scroll", "ethereum", "scroll"),
    market(7777777, "zora", "ethereum", "zora-network"),
    market(crate::eth::tron::TRON_MAINNET, "tron", "tron", "tron"),
];

fn market_of(chain_id: u64) -> Option<&'static Market> {
    MARKETS.iter().find(|market| market.chain_id == chain_id)
}

fn token_text(chain_id: u64, asset: &PricedAsset) -> Option<String> {
    match asset {
        PricedAsset::Token(token) if crate::eth::tron::is_tron(chain_id) => {
            Some(token.tron_base58())
        }
        PricedAsset::Token(token) => Some(token.to_string()),
        PricedAsset::Native | PricedAsset::Issued(_) => None,
    }
}

fn nearest<'a, T>(
    quotes: impl Iterator<Item = &'a (u64, T)>,
    point: &PricePoint,
    reach_secs: u64,
) -> Option<&'a (u64, T)> {
    let middle = point.middle();
    quotes
        .filter(|(at, _)| at.abs_diff(middle) <= reach_secs)
        .min_by_key(|(at, _)| at.abs_diff(middle))
}

fn fixed(raw: &RawValue) -> Option<Fixed> {
    raw.get().trim_matches('"').parse().ok()
}

fn date_of(day: u32) -> Result<Date, io::Error> {
    i32::try_from(day)
        .ok()
        .and_then(|day| day.checked_add(EPOCH_JULIAN_DAY))
        .and_then(|julian| Date::from_julian_day(julian).ok())
        .ok_or_else(|| io::Error::other(format!("day {day} is outside the calendar")))
}

fn day_from(year: &str, month: &str, day: &str) -> Option<u32> {
    let month = time::Month::try_from(month.parse::<u8>().ok()?).ok()?;
    let date = Date::from_calendar_date(year.parse().ok()?, month, day.parse().ok()?).ok()?;
    u32::try_from(date.to_julian_day().checked_sub(EPOCH_JULIAN_DAY)?).ok()
}

fn reason(error: reqwest::Error) -> String {
    let error = error.without_url();
    let mut text = error.to_string();
    let mut cause = std::error::Error::source(&error);
    while let Some(inner) = cause {
        text.push_str(": ");
        text.push_str(&inner.to_string());
        cause = inner.source();
    }
    text
}

async fn fetch(request: RequestBuilder) -> Result<Option<String>, io::Error> {
    let mut attempt = 0;
    loop {
        attempt += 1;
        let Some(request) = request.try_clone() else {
            return Err(io::Error::other("the request cannot be repeated"));
        };
        let failure = match request.timeout(TIMEOUT).send().await {
            Ok(answer) if answer.status() == StatusCode::NOT_FOUND => return Ok(None),
            Ok(answer) if answer.status().is_success() => {
                if answer
                    .content_length()
                    .is_some_and(|length| length > MAX_ANSWER_BYTES as u64)
                {
                    return Err(io::Error::other("the answer is too long"));
                }
                match answer.text().await {
                    Ok(text) if text.len() > MAX_ANSWER_BYTES => {
                        return Err(io::Error::other("the answer is too long"));
                    }
                    Ok(text) => return Ok(Some(text)),
                    Err(error) => reason(error),
                }
            }
            Ok(answer) => {
                let status = answer.status();
                let failure = format!("answered with {status}");
                if status != StatusCode::TOO_MANY_REQUESTS && !status.is_server_error() {
                    return Err(io::Error::other(failure));
                }
                failure
            }
            Err(error) => reason(error),
        };
        if attempt >= ATTEMPTS {
            return Err(io::Error::other(failure));
        }
        tokio::time::sleep(Duration::from_millis(500 * u64::from(attempt * attempt))).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_survive_the_calendar() {
        let day = day_from("2026", "12", "24").unwrap();

        assert_eq!(date_of(day).unwrap().to_string(), "2026-12-24");
        assert_eq!(day_from("1970", "01", "01"), Some(0));
        assert_eq!(day_from("1969", "12", "31"), None);
        assert_eq!(day_from("2026", "13", "01"), None);
    }

    #[test]
    fn the_closest_quote_wins_and_a_far_one_does_not_count() {
        let point = PricePoint::new(PricedAsset::Native, 1_762_000_200);
        let quotes = [(1_761_990_000, 'a'), (1_762_000_300, 'b')];

        assert_eq!(nearest(quotes.iter(), &point, 14_400).unwrap().1, 'b');
        assert!(nearest(quotes[..1].iter(), &point, 600).is_none());
    }
}
