use std::collections::BTreeMap;

use alloy_primitives::U256;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use application::eth::{Appraisal, Quote, ValueBasis, ValueGap, ValueItem};
use domain::eth::{Currency, DAY_SECS, PricedAsset, VALUE_DECIMALS, decimal};

use crate::dto::{ChainParam, parse_address};

const NATIVE: &str = "native";
const ISSUED_PREFIX: &str = "asset:";
const MAX_ISSUED_ID: usize = 20;

#[derive(Debug, Deserialize, ToSchema)]
pub struct ValuationRequest {
    #[serde(default)]
    pub chain: Option<ChainParam>,
    #[schema(example = "CHF")]
    pub currency: String,
    #[serde(default)]
    pub basis: BasisRequest,
    #[serde(default)]
    #[schema(example = "95.5")]
    pub custom_rate: Option<String>,
    pub items: Vec<ValuationItemRequest>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum BasisRequest {
    #[default]
    Transaction,
    Now,
}

impl From<BasisRequest> for ValueBasis {
    fn from(basis: BasisRequest) -> Self {
        match basis {
            BasisRequest::Transaction => Self::Transaction,
            BasisRequest::Now => Self::Now,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ValuationItemRequest {
    #[schema(example = "native")]
    pub asset: String,
    #[schema(example = "1000000")]
    pub amount: String,
    #[serde(default)]
    pub decimals: Option<u8>,
    pub timestamp: u64,
}

impl ValuationItemRequest {
    pub fn into_item(self, native_decimals: u8) -> Result<ValueItem, String> {
        let asset = parse_asset(&self.asset)?;
        let amount = U256::from_str_radix(self.amount.trim(), 10)
            .map_err(|_| "an amount is a whole number of base units".to_owned())?;
        let decimals = if asset == PricedAsset::Native {
            Some(native_decimals)
        } else {
            self.decimals
        };
        Ok(ValueItem {
            asset,
            decimals,
            amount,
            timestamp: self.timestamp,
        })
    }
}

fn parse_asset(raw: &str) -> Result<PricedAsset, String> {
    let raw = raw.trim();
    if raw.eq_ignore_ascii_case(NATIVE) {
        return Ok(PricedAsset::Native);
    }
    if let Some(id) = raw.strip_prefix(ISSUED_PREFIX) {
        return if !id.is_empty()
            && id.len() <= MAX_ISSUED_ID
            && id.bytes().all(|byte| byte.is_ascii_digit())
        {
            Ok(PricedAsset::Issued(id.to_owned()))
        } else {
            Err("an issued asset is asset: and its numeric id".to_owned())
        };
    }
    parse_address(raw).map(PricedAsset::Token)
}

#[derive(Serialize, ToSchema)]
pub struct ValuationResponse {
    #[schema(example = "CHF")]
    currency: String,
    chain_id: u64,
    items: Vec<ValuationItemResponse>,
    quotes: Vec<QuoteResponse>,
    totals: ValuationTotalsResponse,
}

#[derive(Serialize, ToSchema)]
pub struct ValuationItemResponse {
    #[schema(example = "12400.5")]
    value: Option<String>,
    quote: Option<usize>,
    low_confidence: bool,
    #[schema(example = "no_price")]
    gap: Option<&'static str>,
}

#[derive(Serialize, ToSchema)]
pub struct QuoteResponse {
    asset: String,
    #[schema(example = "0.9996")]
    price_usd: String,
    priced_at: u64,
    price_source: String,
    confidence_bps: Option<u16>,
    #[schema(example = "0.79")]
    rate_per_usd: String,
    rate_published_at: u64,
    rate_source: String,
}

#[derive(Serialize, ToSchema)]
pub struct ValuationTotalsResponse {
    #[schema(example = "12400.5")]
    value: String,
    valued: usize,
    low_confidence: usize,
    gaps: BTreeMap<&'static str, usize>,
}

impl From<&Quote> for QuoteResponse {
    fn from(quote: &Quote) -> Self {
        Self {
            asset: quote.asset.to_string(),
            price_usd: quote.price.usd.to_string(),
            priced_at: quote.price.at,
            price_source: quote.price.source.clone(),
            confidence_bps: quote.price.confidence_bps,
            rate_per_usd: quote.rate.per_usd.to_string(),
            rate_published_at: u64::from(quote.rate.published) * DAY_SECS,
            rate_source: quote.rate.source.clone(),
        }
    }
}

impl ValuationResponse {
    pub fn new(chain_id: u64, currency: Currency, appraisal: &Appraisal) -> Self {
        let mut total = U256::ZERO;
        let mut valued = 0;
        let mut low_confidence = 0;
        let mut gaps: BTreeMap<&'static str, usize> = BTreeMap::new();
        let items = appraisal
            .items
            .iter()
            .map(|item| match item {
                Ok(item) => {
                    if item.low_confidence {
                        low_confidence += 1;
                    } else {
                        valued += 1;
                        total = total.saturating_add(item.value);
                    }
                    ValuationItemResponse {
                        value: Some(decimal(item.value, VALUE_DECIMALS)),
                        quote: item.quote,
                        low_confidence: item.low_confidence,
                        gap: None,
                    }
                }
                Err(gap) => {
                    *gaps.entry(ValueGap::as_str(*gap)).or_default() += 1;
                    ValuationItemResponse {
                        value: None,
                        quote: None,
                        low_confidence: false,
                        gap: Some(gap.as_str()),
                    }
                }
            })
            .collect();

        Self {
            currency: currency.to_string(),
            chain_id,
            items,
            quotes: appraisal.quotes.iter().map(QuoteResponse::from).collect(),
            totals: ValuationTotalsResponse {
                value: decimal(total, VALUE_DECIMALS),
                valued,
                low_confidence,
                gaps,
            },
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct CurrenciesResponse {
    enabled: bool,
    max_items: usize,
    currencies: Vec<CurrencyResponse>,
}

#[derive(Serialize, ToSchema)]
pub struct CurrencyResponse {
    #[schema(example = "CHF")]
    code: String,
    #[schema(example = "ecb")]
    source: String,
}

impl CurrenciesResponse {
    pub fn new(currencies: Option<Vec<(Currency, String)>>, max_items: usize) -> Self {
        Self {
            enabled: currencies.is_some(),
            max_items,
            currencies: currencies
                .unwrap_or_default()
                .into_iter()
                .map(|(code, source)| CurrencyResponse {
                    code: code.to_string(),
                    source,
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use application::eth::Valued;
    use serde_json::json;

    use super::*;

    #[test]
    fn an_asset_is_native_a_contract_or_a_number() {
        assert_eq!(parse_asset("native"), Ok(PricedAsset::Native));
        assert_eq!(
            parse_asset("asset:1002000"),
            Ok(PricedAsset::Issued("1002000".to_owned()))
        );
        assert!(parse_asset("TR7NHqjeKQxGTCi8q8ZY4pL8otSzgjLj6t").is_ok());
        for bad in ["USDT", "asset:", "asset:1'--", ""] {
            assert!(parse_asset(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_shallow_price_and_a_missing_one_stay_out_of_the_total() {
        let worth = |value: u64, low_confidence| {
            Ok(Valued {
                value: U256::from(value),
                quote: None,
                low_confidence,
            })
        };
        let appraisal = Appraisal {
            items: vec![
                worth(1_500_000, false),
                worth(9_000_000, true),
                Err(ValueGap::NoPrice),
            ],
            quotes: Vec::new(),
        };

        let encoded = serde_json::to_value(ValuationResponse::new(
            1,
            "CHF".parse().unwrap(),
            &appraisal,
        ))
        .unwrap();

        assert_eq!(
            encoded["totals"],
            json!({"value": "1.5", "valued": 1, "low_confidence": 1, "gaps": {"no_price": 1}})
        );
        assert_eq!(encoded["items"][2]["gap"], "no_price");
        assert_eq!(encoded["items"][2]["value"], json!(null));
    }
}
