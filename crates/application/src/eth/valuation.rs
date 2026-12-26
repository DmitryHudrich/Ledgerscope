use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    io,
    sync::{Arc, RwLock},
};

use alloy_primitives::U256;

use domain::eth::{
    Currency, DAY_SECS, Fixed, FxRate, PricePoint, PricedAsset, UsdPrice, appraise, day_of,
};

const MISS_TTL_SECS: u64 = DAY_SECS;
const FRESH_SECS: u64 = 3_600;
const CARRY_DAYS: u32 = 10;
const MEMORY_POINTS: usize = 200_000;
const USD_SOURCE: &str = "usd";
const CUSTOM_SOURCE: &str = "user";

#[derive(Debug, Default)]
pub struct PriceAnswer {
    pub found: HashMap<PricePoint, UsdPrice>,
    pub failed: HashSet<PricePoint>,
}

#[async_trait::async_trait]
pub trait PriceSource: Send + Sync {
    fn name(&self) -> &str;

    fn serves(&self, chain_id: u64) -> bool;

    async fn prices(&self, chain_id: u64, wanted: &[PricePoint]) -> PriceAnswer;
}

#[derive(Clone, Debug)]
pub struct StoredPrice {
    pub price: Option<UsdPrice>,
    pub checked_at: u64,
}

#[async_trait::async_trait]
pub trait PriceStore: Send + Sync {
    async fn prices(
        &self,
        chain_id: u64,
        wanted: &[PricePoint],
    ) -> Result<HashMap<PricePoint, StoredPrice>, io::Error>;

    async fn remember_prices(
        &self,
        chain_id: u64,
        prices: &[(PricePoint, StoredPrice)],
    ) -> Result<(), io::Error>;
}

#[async_trait::async_trait]
pub trait FxSource: Send + Sync {
    fn name(&self) -> &str;

    fn currencies(&self) -> Vec<Currency>;

    async fn published(
        &self,
        currency: Currency,
        from_day: u32,
        to_day: u32,
    ) -> Result<BTreeMap<u32, Fixed>, io::Error>;
}

#[async_trait::async_trait]
pub trait FxStore: Send + Sync {
    async fn rates(
        &self,
        currency: Currency,
        days: &[u32],
    ) -> Result<HashMap<u32, FxRate>, io::Error>;

    async fn remember_rates(&self, currency: Currency, rates: &[FxRate]) -> Result<(), io::Error>;
}

#[derive(Default)]
pub struct MemoryQuotes {
    prices: RwLock<HashMap<(u64, PricePoint), StoredPrice>>,
    rates: RwLock<HashMap<(Currency, u32), FxRate>>,
}

fn poisoned<T>(_: T) -> io::Error {
    io::Error::other("the quote cache is poisoned")
}

#[async_trait::async_trait]
impl PriceStore for MemoryQuotes {
    async fn prices(
        &self,
        chain_id: u64,
        wanted: &[PricePoint],
    ) -> Result<HashMap<PricePoint, StoredPrice>, io::Error> {
        let held = self.prices.read().map_err(poisoned)?;
        Ok(wanted
            .iter()
            .filter_map(|point| {
                let stored = held.get(&(chain_id, point.clone()))?;
                Some((point.clone(), stored.clone()))
            })
            .collect())
    }

    async fn remember_prices(
        &self,
        chain_id: u64,
        prices: &[(PricePoint, StoredPrice)],
    ) -> Result<(), io::Error> {
        let mut held = self.prices.write().map_err(poisoned)?;
        if held.len() + prices.len() > MEMORY_POINTS {
            held.clear();
        }
        held.extend(
            prices
                .iter()
                .map(|(point, stored)| ((chain_id, point.clone()), stored.clone())),
        );
        Ok(())
    }
}

#[async_trait::async_trait]
impl FxStore for MemoryQuotes {
    async fn rates(
        &self,
        currency: Currency,
        days: &[u32],
    ) -> Result<HashMap<u32, FxRate>, io::Error> {
        let held = self.rates.read().map_err(poisoned)?;
        Ok(days
            .iter()
            .filter_map(|day| Some((*day, held.get(&(currency, *day))?.clone())))
            .collect())
    }

    async fn remember_rates(&self, currency: Currency, rates: &[FxRate]) -> Result<(), io::Error> {
        let mut held = self.rates.write().map_err(poisoned)?;
        if held.len() + rates.len() > MEMORY_POINTS {
            held.clear();
        }
        held.extend(
            rates
                .iter()
                .map(|rate| ((currency, rate.day), rate.clone())),
        );
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct ValueItem {
    pub asset: PricedAsset,
    pub decimals: Option<u8>,
    pub amount: U256,
    pub timestamp: u64,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ValueBasis {
    #[default]
    Transaction,
    Now,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ValueGap {
    UnsupportedChain,
    NoPrice,
    UnknownDecimals,
    NoRate,
    Unavailable,
    TooLarge,
}

impl ValueGap {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UnsupportedChain => "unsupported_chain",
            Self::NoPrice => "no_price",
            Self::UnknownDecimals => "unknown_decimals",
            Self::NoRate => "no_rate",
            Self::Unavailable => "unavailable",
            Self::TooLarge => "too_large",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Valued {
    pub value: U256,
    pub quote: Option<usize>,
    pub low_confidence: bool,
}

#[derive(Clone, Debug)]
pub struct Quote {
    pub asset: PricedAsset,
    pub price: UsdPrice,
    pub rate: FxRate,
}

#[derive(Debug, Default)]
pub struct Appraisal {
    pub items: Vec<Result<Valued, ValueGap>>,
    pub quotes: Vec<Quote>,
}

#[derive(Debug, Eq, PartialEq)]
pub enum ValuationError {
    UnknownCurrency(Currency),
}

#[derive(Clone, Copy, Debug)]
pub struct ValueRequest {
    pub chain_id: u64,
    pub currency: Currency,
    pub custom_rate: Option<Fixed>,
    pub basis: ValueBasis,
    pub now: u64,
}

pub struct ValuationService {
    sources: Vec<Arc<dyn PriceSource>>,
    prices: Arc<dyn PriceStore>,
    fx_sources: Vec<Arc<dyn FxSource>>,
    rates: Arc<dyn FxStore>,
    min_confidence_bps: u16,
}

enum Priced {
    Known(UsdPrice),
    Missing,
    Unavailable,
}

impl ValuationService {
    pub fn new(
        sources: Vec<Arc<dyn PriceSource>>,
        prices: Arc<dyn PriceStore>,
        fx_sources: Vec<Arc<dyn FxSource>>,
        rates: Arc<dyn FxStore>,
        min_confidence_bps: u16,
    ) -> Self {
        Self {
            sources,
            prices,
            fx_sources,
            rates,
            min_confidence_bps,
        }
    }

    pub fn currencies(&self) -> Vec<(Currency, String)> {
        let mut listed = BTreeMap::from([(Currency::USD, USD_SOURCE.to_owned())]);
        for source in &self.fx_sources {
            for currency in source.currencies() {
                listed
                    .entry(currency)
                    .or_insert_with(|| source.name().to_owned());
            }
        }
        listed.into_iter().collect()
    }

    pub fn serves(&self, chain_id: u64) -> bool {
        self.sources.iter().any(|source| source.serves(chain_id))
    }

    fn fx_source(&self, currency: Currency) -> Option<&Arc<dyn FxSource>> {
        self.fx_sources
            .iter()
            .find(|source| source.currencies().contains(&currency))
    }

    pub async fn value(
        &self,
        request: ValueRequest,
        items: &[ValueItem],
    ) -> Result<Appraisal, ValuationError> {
        let ValueRequest {
            chain_id,
            currency,
            custom_rate,
            basis,
            now,
        } = request;
        if custom_rate.is_none() && currency != Currency::USD && self.fx_source(currency).is_none()
        {
            return Err(ValuationError::UnknownCurrency(currency));
        }
        let moment = |item: &ValueItem| match basis {
            ValueBasis::Transaction => item.timestamp.min(now),
            ValueBasis::Now => now,
        };
        if !self.serves(chain_id) {
            return Ok(Appraisal {
                items: items
                    .iter()
                    .map(|_| Err(ValueGap::UnsupportedChain))
                    .collect(),
                quotes: Vec::new(),
            });
        }

        let priced: Vec<&ValueItem> = items
            .iter()
            .filter(|item| item.decimals.is_some() && !item.amount.is_zero())
            .collect();
        let points: BTreeSet<PricePoint> = priced
            .iter()
            .map(|item| PricePoint::new(item.asset.clone(), moment(item)))
            .collect();
        let days: BTreeSet<u32> = priced.iter().map(|item| day_of(moment(item))).collect();

        let (prices, rates) = tokio::join!(
            self.prices_at(chain_id, points.into_iter().collect(), now),
            self.rates_on(currency, custom_rate, &days, day_of(now)),
        );

        let mut quotes: Vec<Quote> = Vec::new();
        let mut quoted: HashMap<(PricePoint, u32), usize> = HashMap::new();
        let mut valued = Vec::with_capacity(items.len());
        for item in items {
            valued.push(self.value_one(
                item,
                moment(item),
                &prices,
                &rates,
                &mut |point, day, price, rate| {
                    *quoted.entry((point, day)).or_insert_with(|| {
                        quotes.push(Quote {
                            asset: item.asset.clone(),
                            price: price.clone(),
                            rate: rate.clone(),
                        });
                        quotes.len() - 1
                    })
                },
            ));
        }

        Ok(Appraisal {
            items: valued,
            quotes,
        })
    }

    fn value_one(
        &self,
        item: &ValueItem,
        at: u64,
        prices: &HashMap<PricePoint, Priced>,
        rates: &Result<HashMap<u32, FxRate>, io::Error>,
        quote: &mut dyn FnMut(PricePoint, u32, &UsdPrice, &FxRate) -> usize,
    ) -> Result<Valued, ValueGap> {
        if item.amount.is_zero() {
            return Ok(Valued {
                value: U256::ZERO,
                quote: None,
                low_confidence: false,
            });
        }
        let decimals = item.decimals.ok_or(ValueGap::UnknownDecimals)?;
        let point = PricePoint::new(item.asset.clone(), at);
        let price = match prices.get(&point) {
            Some(Priced::Known(price)) => price,
            Some(Priced::Missing) => return Err(ValueGap::NoPrice),
            Some(Priced::Unavailable) | None => return Err(ValueGap::Unavailable),
        };
        let day = day_of(at);
        let rate = rates
            .as_ref()
            .map_err(|_| ValueGap::Unavailable)?
            .get(&day)
            .ok_or(ValueGap::NoRate)?;
        let value =
            appraise(item.amount, decimals, price.usd, rate.per_usd).ok_or(ValueGap::TooLarge)?;
        let low_confidence = price
            .confidence_bps
            .is_some_and(|confidence| confidence < self.min_confidence_bps);

        Ok(Valued {
            value,
            quote: Some(quote(point, day, price, rate)),
            low_confidence,
        })
    }

    async fn prices_at(
        &self,
        chain_id: u64,
        wanted: Vec<PricePoint>,
        now: u64,
    ) -> HashMap<PricePoint, Priced> {
        if wanted.is_empty() {
            return HashMap::new();
        }
        let stored = match self.prices.prices(chain_id, &wanted).await {
            Ok(stored) => stored,
            Err(error) => {
                tracing::warn!("going on without the stored prices: {error}");
                HashMap::new()
            }
        };

        let mut known: HashMap<PricePoint, Priced> = HashMap::with_capacity(wanted.len());
        let mut missing: Vec<PricePoint> = Vec::new();
        for point in wanted {
            match stored.get(&point) {
                Some(StoredPrice {
                    price: Some(price), ..
                }) => {
                    known.insert(point, Priced::Known(price.clone()));
                }
                Some(StoredPrice { checked_at, .. })
                    if checked_at.saturating_add(MISS_TTL_SECS) > now =>
                {
                    known.insert(point, Priced::Missing);
                }
                _ => missing.push(point),
            }
        }

        let mut unsure: HashSet<PricePoint> = HashSet::new();
        let mut fresh: Vec<(PricePoint, StoredPrice)> = Vec::new();
        for source in self.sources.iter().filter(|source| source.serves(chain_id)) {
            if missing.is_empty() {
                break;
            }
            let mut answer = source.prices(chain_id, &missing).await;
            unsure.extend(answer.failed);
            missing.retain(|point| {
                let Some(price) = answer.found.remove(point) else {
                    return true;
                };
                fresh.push((
                    point.clone(),
                    StoredPrice {
                        price: Some(price.clone()),
                        checked_at: now,
                    },
                ));
                known.insert(point.clone(), Priced::Known(price));
                false
            });
        }

        for point in missing {
            if unsure.contains(&point) {
                known.insert(point, Priced::Unavailable);
                continue;
            }
            if point.bucket.saturating_add(FRESH_SECS) < now {
                fresh.push((
                    point.clone(),
                    StoredPrice {
                        price: None,
                        checked_at: now,
                    },
                ));
            }
            known.insert(point, Priced::Missing);
        }

        if !fresh.is_empty()
            && let Err(error) = self.prices.remember_prices(chain_id, &fresh).await
        {
            tracing::warn!("could not keep {} prices: {error}", fresh.len());
        }
        known
    }

    async fn rates_on(
        &self,
        currency: Currency,
        custom: Option<Fixed>,
        days: &BTreeSet<u32>,
        today: u32,
    ) -> Result<HashMap<u32, FxRate>, io::Error> {
        let flat = match custom {
            Some(rate) => Some((rate, CUSTOM_SOURCE)),
            None if currency == Currency::USD => Some((Fixed::one(), USD_SOURCE)),
            None => None,
        };
        if let Some((per_usd, source)) = flat {
            return Ok(days
                .iter()
                .map(|day| {
                    (
                        *day,
                        FxRate {
                            day: *day,
                            per_usd,
                            published: *day,
                            source: source.to_owned(),
                        },
                    )
                })
                .collect());
        }

        let wanted: Vec<u32> = days.iter().copied().collect();
        let mut rates = match self.rates.rates(currency, &wanted).await {
            Ok(rates) => rates,
            Err(error) => {
                tracing::warn!("going on without the stored exchange rates: {error}");
                HashMap::new()
            }
        };
        let missing: Vec<u32> = wanted
            .into_iter()
            .filter(|day| !rates.contains_key(day))
            .collect();
        let (Some(first), Some(last)) = (missing.first(), missing.last()) else {
            return Ok(rates);
        };
        let Some(source) = self.fx_source(currency) else {
            return Ok(rates);
        };

        let published = source
            .published(currency, first.saturating_sub(CARRY_DAYS), *last)
            .await
            .inspect_err(|error| {
                tracing::warn!(
                    "{} did not tell the {currency} rate: {error}",
                    source.name()
                );
            })?;
        let carried = carry(&published, *first, *last, source.name());
        let settled: Vec<FxRate> = carried
            .iter()
            .filter(|rate| rate.day < today)
            .cloned()
            .collect();
        if !settled.is_empty()
            && let Err(error) = self.rates.remember_rates(currency, &settled).await
        {
            tracing::warn!("could not keep the {currency} rates: {error}");
        }
        rates.extend(
            carried
                .into_iter()
                .filter(|rate| days.contains(&rate.day))
                .map(|rate| (rate.day, rate)),
        );
        Ok(rates)
    }
}

fn carry(published: &BTreeMap<u32, Fixed>, first: u32, last: u32, source: &str) -> Vec<FxRate> {
    (first..=last)
        .filter_map(|day| {
            let (published, per_usd) = published
                .range(day.saturating_sub(CARRY_DAYS)..=day)
                .next_back()?;
            Some(FxRate {
                day,
                per_usd: *per_usd,
                published: *published,
                source: source.to_owned(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use domain::eth::EthAddress;

    use super::*;

    const NOW: u64 = 1_800_000_000;
    const FRIDAY: u32 = 20_440;

    struct Market {
        calls: AtomicUsize,
        broken: bool,
        confidence: u16,
    }

    impl Market {
        fn new() -> Self {
            Self {
                calls: AtomicUsize::new(0),
                broken: false,
                confidence: 9_900,
            }
        }
    }

    #[async_trait::async_trait]
    impl PriceSource for Market {
        fn name(&self) -> &str {
            "market"
        }

        fn serves(&self, chain_id: u64) -> bool {
            chain_id == 1
        }

        async fn prices(&self, _chain_id: u64, wanted: &[PricePoint]) -> PriceAnswer {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if self.broken {
                return PriceAnswer {
                    failed: wanted.iter().cloned().collect(),
                    ..PriceAnswer::default()
                };
            }
            PriceAnswer {
                found: wanted
                    .iter()
                    .filter(|point| point.asset == PricedAsset::Native)
                    .map(|point| {
                        (
                            point.clone(),
                            UsdPrice {
                                usd: "2000".parse().unwrap(),
                                at: point.middle(),
                                confidence_bps: Some(self.confidence),
                                source: "market".to_owned(),
                            },
                        )
                    })
                    .collect(),
                failed: HashSet::new(),
            }
        }
    }

    struct Bank;

    #[async_trait::async_trait]
    impl FxSource for Bank {
        fn name(&self) -> &str {
            "bank"
        }

        fn currencies(&self) -> Vec<Currency> {
            vec!["CHF".parse().unwrap()]
        }

        async fn published(
            &self,
            _currency: Currency,
            _from_day: u32,
            _to_day: u32,
        ) -> Result<BTreeMap<u32, Fixed>, io::Error> {
            Ok(BTreeMap::from([(FRIDAY, "0.8".parse().unwrap())]))
        }
    }

    fn service(market: Arc<Market>) -> ValuationService {
        let memory = Arc::new(MemoryQuotes::default());
        ValuationService::new(
            vec![market],
            memory.clone(),
            vec![Arc::new(Bank)],
            memory,
            8_000,
        )
    }

    fn request(currency: &str) -> ValueRequest {
        ValueRequest {
            chain_id: 1,
            currency: currency.parse().unwrap(),
            custom_rate: None,
            basis: ValueBasis::Transaction,
            now: NOW,
        }
    }

    fn ether(day: u32) -> ValueItem {
        ValueItem {
            asset: PricedAsset::Native,
            decimals: Some(18),
            amount: U256::from(10u8).pow(U256::from(18u8)),
            timestamp: u64::from(day) * DAY_SECS + 60,
        }
    }

    fn token(decimals: Option<u8>) -> ValueItem {
        ValueItem {
            asset: PricedAsset::Token(EthAddress::from([7; 20])),
            decimals,
            ..ether(FRIDAY)
        }
    }

    #[tokio::test]
    async fn a_weekend_takes_the_last_published_rate() {
        let sunday = FRIDAY + 2;
        let answer = service(Arc::new(Market::new()))
            .value(request("CHF"), &[ether(sunday)])
            .await
            .unwrap();

        assert_eq!(answer.items[0].unwrap().value, U256::from(1_600_000_000u64));
        assert_eq!(answer.quotes[0].rate.day, sunday);
        assert_eq!(answer.quotes[0].rate.published, FRIDAY);
    }

    #[tokio::test]
    async fn a_price_is_asked_only_once_and_so_is_its_absence() {
        let market = Arc::new(Market::new());
        let service = service(market.clone());
        let items = [ether(FRIDAY), token(Some(18))];

        service.value(request("USD"), &items).await.unwrap();
        let again = service.value(request("USD"), &items).await.unwrap();

        assert!(again.items[0].is_ok());
        assert_eq!(again.items[1], Err(ValueGap::NoPrice));
        assert_eq!(market.calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn an_outage_is_not_mistaken_for_a_worthless_token() {
        let market = Arc::new(Market {
            broken: true,
            ..Market::new()
        });
        let service = service(market.clone());

        for _ in 0..2 {
            let answer = service
                .value(request("USD"), &[ether(FRIDAY)])
                .await
                .unwrap();
            assert_eq!(answer.items[0], Err(ValueGap::Unavailable));
        }
        assert_eq!(market.calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn unknown_decimals_are_never_guessed() {
        let answer = service(Arc::new(Market::new()))
            .value(request("USD"), &[token(None)])
            .await
            .unwrap();

        assert_eq!(answer.items[0], Err(ValueGap::UnknownDecimals));
    }

    #[tokio::test]
    async fn a_shallow_price_is_flagged() {
        let answer = service(Arc::new(Market {
            confidence: 5_000,
            ..Market::new()
        }))
        .value(request("USD"), &[ether(FRIDAY)])
        .await
        .unwrap();

        assert!(answer.items[0].unwrap().low_confidence);
    }

    #[tokio::test]
    async fn your_own_rate_needs_no_bank() {
        let answer = service(Arc::new(Market::new()))
            .value(
                ValueRequest {
                    custom_rate: Some("95.5".parse().unwrap()),
                    ..request("RUB")
                },
                &[ether(FRIDAY)],
            )
            .await
            .unwrap();

        assert_eq!(
            answer.items[0].unwrap().value,
            U256::from(191_000_000_000u64)
        );
        assert_eq!(answer.quotes[0].rate.source, "user");
    }

    #[tokio::test]
    async fn a_currency_nobody_publishes_is_refused() {
        let refused = service(Arc::new(Market::new()))
            .value(request("XYZ"), &[ether(FRIDAY)])
            .await;

        assert_eq!(
            refused.unwrap_err(),
            ValuationError::UnknownCurrency("XYZ".parse().unwrap())
        );
    }

    #[tokio::test]
    async fn a_chain_without_a_market_is_said_so() {
        let answer = service(Arc::new(Market::new()))
            .value(
                ValueRequest {
                    chain_id: 11_155_111,
                    ..request("USD")
                },
                &[ether(FRIDAY)],
            )
            .await
            .unwrap();

        assert_eq!(answer.items[0], Err(ValueGap::UnsupportedChain));
    }

    #[tokio::test]
    async fn nothing_moved_is_worth_nothing_without_a_price() {
        let answer = service(Arc::new(Market::new()))
            .value(
                request("USD"),
                &[ValueItem {
                    amount: U256::ZERO,
                    ..token(None)
                }],
            )
            .await
            .unwrap();

        assert_eq!(answer.items[0].unwrap().value, U256::ZERO);
        assert!(answer.quotes.is_empty());
    }
}
