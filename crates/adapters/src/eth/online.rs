use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    io,
    path::{Path, PathBuf},
    str::FromStr,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use application::eth::ports::{
    FetchRequest, LabelProvider, ProviderInfo, QueueControl, RefetchError, RefetchProgress,
    StoredLabel,
};
use domain::eth::{AddressLabel, EthAddress};
use serde::{Deserialize, Serialize};
use tokio::{io::AsyncWriteExt, sync::Notify};

use crate::eth::rate_limiter::RateLimiter;

const FAILURES_BEFORE_GIVING_UP: usize = 3;
const COOLDOWNS_BEFORE_GIVING_UP: usize = 3;
const SAVE_EVERY: usize = 25;
const COMPACT_AFTER: usize = 1_000;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Found {
    pub labels: Vec<String>,
    pub warnings: Vec<String>,
}

impl From<Vec<String>> for Found {
    fn from(labels: Vec<String>) -> Self {
        Self {
            labels,
            warnings: Vec::new(),
        }
    }
}

pub enum Answer {
    Labels(Found),
    Cooldown(Duration),
    Rejected,
    Failed,
}

#[async_trait::async_trait]
pub trait LabelFetcher: Send + Sync {
    fn name(&self) -> &str;

    fn requests(&self) -> usize {
        1
    }

    fn revision(&self) -> u32 {
        0
    }

    async fn fetch(&self, address: &EthAddress) -> Answer;
}

#[derive(Clone, Serialize, Deserialize)]
struct Entry {
    labels: Vec<String>,
    #[serde(default)]
    warnings: Vec<String>,
    at: u64,
    #[serde(default)]
    revision: u32,
}

impl Entry {
    fn labels(&self, source: &str) -> impl Iterator<Item = AddressLabel> {
        let named = self
            .labels
            .iter()
            .map(|value| AddressLabel::new(value.clone(), source.to_owned()));
        let warned = self
            .warnings
            .iter()
            .map(|value| AddressLabel::warning(value.clone(), source.to_owned()));
        named.chain(warned)
    }
}

#[derive(Serialize, Deserialize)]
struct Line {
    address: String,
    #[serde(flatten)]
    entry: Entry,
}

#[derive(Default)]
struct Store {
    entries: HashMap<EthAddress, Entry>,
    unsaved: HashSet<EthAddress>,
}

#[derive(Default)]
struct Journal {
    lines: usize,
    torn: bool,
}

#[derive(Default)]
struct Queue {
    pending: VecDeque<EthAddress>,
    queued: HashSet<EthAddress>,
    running: bool,
    paused: bool,
    generation: u64,
}

struct Shared {
    fetcher: Arc<dyn LabelFetcher>,
    limiter: RateLimiter,
    inner: Arc<dyn LabelProvider>,
    store: Mutex<Store>,
    path: Option<PathBuf>,
    journal: tokio::sync::Mutex<Journal>,
    rejected: AtomicBool,
    queue: Mutex<Queue>,
    wake: Notify,
    progress: Mutex<RefetchProgress>,
}

pub struct OnlineLabels {
    shared: Arc<Shared>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or_default()
}

fn load(name: &str, path: &PathBuf) -> HashMap<EthAddress, Entry> {
    let raw = match std::fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return HashMap::new(),
        Err(error) => {
            tracing::warn!("could not read the stored {name} labels: {error}");
            return HashMap::new();
        }
    };
    let parsed: BTreeMap<String, Entry> = match serde_json::from_str(&raw) {
        Ok(parsed) => parsed,
        Err(error) => {
            tracing::warn!("the stored {name} labels are unreadable, starting empty: {error}");
            return HashMap::new();
        }
    };
    let stored: HashMap<EthAddress, Entry> = parsed
        .into_iter()
        .filter_map(|(address, entry)| Some((EthAddress::from_str(&address).ok()?, entry)))
        .collect();
    stored
}

fn journal_of(path: &Path) -> PathBuf {
    path.with_extension("json.journal")
}

fn replay(name: &str, path: &Path, entries: &mut HashMap<EthAddress, Entry>) -> Journal {
    let raw = match std::fs::read(path) {
        Ok(raw) => raw,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Journal::default(),
        Err(error) => {
            tracing::warn!("could not read the journal of the {name} labels: {error}");
            return Journal::default();
        }
    };
    let mut journal = Journal {
        lines: 0,
        torn: raw.last().is_some_and(|byte| *byte != b'\n'),
    };
    let mut unreadable = 0;
    for line in raw.split(|byte| *byte == b'\n') {
        if line.is_empty() {
            continue;
        }
        journal.lines += 1;
        let parsed = serde_json::from_slice::<Line>(line)
            .ok()
            .and_then(|line| Some((EthAddress::from_str(&line.address).ok()?, line.entry)));
        match parsed {
            Some((address, entry)) => {
                entries.insert(address, entry);
            }
            None => unreadable += 1,
        }
    }
    if unreadable > 0 {
        tracing::warn!("skipped {unreadable} unreadable lines in the journal of the {name} labels");
    }
    journal
}

async fn append(path: &Path, body: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .await?;
    file.write_all(body).await?;
    file.flush().await
}

async fn replace(path: &Path, body: &[u8]) -> io::Result<()> {
    let temporary = path.with_extension("json.tmp");
    let mut file = tokio::fs::File::create(&temporary).await?;
    file.write_all(body).await?;
    file.sync_all().await?;
    drop(file);
    tokio::fs::rename(&temporary, path).await
}

fn merged(left: RefetchProgress, right: RefetchProgress) -> RefetchProgress {
    let provider = match (left.total > 0, right.total > 0) {
        (true, true) => None,
        (true, false) => left.provider,
        (false, true) => right.provider,
        (false, false) => left.provider.or(right.provider),
    };
    let running = left.running || right.running;
    let paused = running && (!left.running || left.paused) && (!right.running || right.paused);
    RefetchProgress {
        running,
        paused,
        provider,
        total: left.total + right.total,
        done: left.done + right.done,
        failed: left.failed + right.failed,
        note: left.note.or(right.note),
    }
}

impl OnlineLabels {
    pub fn new(
        fetcher: Arc<dyn LabelFetcher>,
        rps: u32,
        path: Option<PathBuf>,
        inner: Arc<dyn LabelProvider>,
    ) -> Self {
        let mut entries = HashMap::new();
        let mut journal = Journal::default();
        if let Some(path) = &path {
            let name = fetcher.name();
            entries = load(name, path);
            journal = replay(name, &journal_of(path), &mut entries);
            tracing::info!("loaded the {name} labels of {} addresses", entries.len());
        }
        Self {
            shared: Arc::new(Shared {
                fetcher,
                limiter: RateLimiter::new(rps),
                inner,
                store: Mutex::new(Store {
                    entries,
                    unsaved: HashSet::new(),
                }),
                path,
                journal: tokio::sync::Mutex::new(journal),
                rejected: AtomicBool::new(false),
                queue: Mutex::new(Queue::default()),
                wake: Notify::new(),
                progress: Mutex::new(RefetchProgress::default()),
            }),
        }
    }

    pub fn refresh_outdated(&self) -> usize {
        let revision = self.shared.fetcher.revision();
        let mut outdated: Vec<(bool, EthAddress)> = self
            .shared
            .store()
            .entries
            .iter()
            .filter(|(_, entry)| entry.revision < revision)
            .map(|(address, entry)| (entry.labels.is_empty(), *address))
            .collect();
        outdated.sort_by_key(|(empty, _)| *empty);
        let count = outdated.len();
        let addresses = outdated.into_iter().map(|(_, address)| address).collect();
        self.shared.enqueue(addresses, false);
        count
    }
}

impl Shared {
    fn name(&self) -> &str {
        self.fetcher.name()
    }

    fn store(&self) -> MutexGuard<'_, Store> {
        self.store.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn state(&self) -> MutexGuard<'_, RefetchProgress> {
        self.progress.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn line(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn remember(&self, address: EthAddress, found: Found) {
        let entry = Entry {
            labels: found.labels,
            warnings: found.warnings,
            at: now(),
            revision: self.fetcher.revision(),
        };
        let mut store = self.store();
        store.entries.insert(address, entry);
        if self.path.is_some() {
            store.unsaved.insert(address);
        }
    }

    async fn persist(&self) {
        let Some(path) = self.path.as_ref() else {
            return;
        };
        let name = self.name();
        let mut journal = self.journal.lock().await;

        let (changed, lines) = self.unsaved();
        if !changed.is_empty() {
            let mut body = Vec::new();
            if journal.torn {
                body.push(b'\n');
            }
            body.extend_from_slice(&lines);
            if let Err(error) = append(&journal_of(path), &body).await {
                tracing::warn!("could not save the {name} labels: {error}");
                journal.torn = true;
                self.store().unsaved.extend(changed);
                return;
            }
            journal.torn = false;
            journal.lines += changed.len();
        }

        if journal.lines <= COMPACT_AFTER.max(self.store().entries.len()) {
            return;
        }
        if let Err(error) = self.compact(path).await {
            tracing::warn!("could not compact the {name} labels: {error}");
            return;
        }
        *journal = Journal::default();
    }

    fn unsaved(&self) -> (Vec<EthAddress>, Vec<u8>) {
        let mut store = self.store();
        let changed: Vec<EthAddress> = store.unsaved.drain().collect();
        let mut lines = Vec::new();
        for address in &changed {
            let Some(entry) = store.entries.get(address) else {
                continue;
            };
            let line = Line {
                address: address.to_string(),
                entry: entry.clone(),
            };
            match serde_json::to_vec(&line) {
                Ok(line) => {
                    lines.extend_from_slice(&line);
                    lines.push(b'\n');
                }
                Err(error) => {
                    tracing::warn!("could not encode a {} label: {error}", self.name());
                }
            }
        }
        (changed, lines)
    }

    async fn compact(&self, path: &Path) -> io::Result<()> {
        let snapshot: BTreeMap<String, Entry> = self
            .store()
            .entries
            .iter()
            .map(|(address, entry)| (address.to_string(), entry.clone()))
            .collect();
        replace(path, &serde_json::to_vec(&snapshot)?).await?;
        tokio::fs::remove_file(journal_of(path)).await
    }

    async fn lookup(&self, address: &EthAddress) -> Answer {
        let _permit = self.limiter.acquire(self.fetcher.requests()).await;
        self.fetcher.fetch(address).await
    }

    async fn pause(&self, cooldown: Duration) {
        tracing::warn!(
            "{} is rate limiting, pausing label lookups for {}s",
            self.name(),
            cooldown.as_secs()
        );
        self.limiter.throttle(cooldown).await;
        self.limiter.slow_down().await;
    }

    fn reject(&self) {
        tracing::warn!(
            "{} refused the API key, running without its labels until restart",
            self.name()
        );
        self.rejected.store(true, Ordering::Relaxed);
    }

    fn enqueue(self: &Arc<Self>, addresses: Vec<EthAddress>, force: bool) {
        let fresh: Vec<EthAddress> = {
            let store = self.store();
            let revision = self.fetcher.revision();
            let answered = |address: &EthAddress| {
                store
                    .entries
                    .get(address)
                    .is_some_and(|entry| entry.revision >= revision)
            };
            let mut seen = HashSet::new();
            addresses
                .into_iter()
                .filter(|address| seen.insert(*address) && (force || !answered(address)))
                .collect()
        };

        let mut line = self.line();
        let mut added = 0;
        for address in fresh {
            if line.queued.insert(address) {
                line.pending.push_back(address);
                added += 1;
            }
        }
        if added == 0 {
            return;
        }

        let mut state = self.state();
        if line.running {
            state.total += added;
            return;
        }
        *state = RefetchProgress {
            running: true,
            paused: false,
            provider: Some(self.name().to_owned()),
            total: added,
            done: 0,
            failed: 0,
            note: None,
        };
        line.running = true;
        line.paused = false;
        let generation = line.generation;
        drop(state);
        drop(line);
        tokio::spawn(Arc::clone(self).run(generation));
    }

    fn next(
        &self,
        generation: u64,
        retry: &mut Vec<EthAddress>,
        retrying: &mut bool,
    ) -> Option<EthAddress> {
        let mut line = self.line();
        if line.generation != generation {
            return None;
        }
        if line.pending.is_empty() && !*retrying && !retry.is_empty() {
            *retrying = true;
            for address in std::mem::take(retry) {
                if line.queued.insert(address) {
                    line.pending.push_back(address);
                }
            }
        }
        match line.pending.pop_front() {
            Some(address) => {
                line.queued.remove(&address);
                Some(address)
            }
            None => {
                line.running = false;
                None
            }
        }
    }

    fn update(&self, generation: u64, apply: impl FnOnce(&mut RefetchProgress)) {
        let line = self.line();
        if line.generation == generation {
            apply(&mut self.state());
        }
    }

    fn give_up(&self, generation: u64, lost: usize) {
        let mut line = self.line();
        if line.generation != generation {
            return;
        }
        let left = line.pending.len() + lost;
        line.pending.clear();
        line.queued.clear();
        line.running = false;
        let mut state = self.state();
        state.failed += left;
        state.done += left;
    }

    fn pause_queue(&self) {
        let mut line = self.line();
        if line.running {
            line.paused = true;
            self.state().paused = true;
        }
    }

    fn resume_queue(&self) {
        let mut line = self.line();
        line.paused = false;
        self.state().paused = false;
        drop(line);
        self.wake.notify_waiters();
    }

    fn cancel_queue(&self) {
        let mut line = self.line();
        if !line.running {
            return;
        }
        line.generation += 1;
        line.pending.clear();
        line.queued.clear();
        line.running = false;
        line.paused = false;
        let mut state = self.state();
        state.running = false;
        state.paused = false;
        state.total = state.done;
        state.note = Some("Cancelled".to_owned());
        drop(state);
        drop(line);
        self.wake.notify_waiters();
    }

    async fn resumed(&self, generation: u64) {
        loop {
            let woken = self.wake.notified();
            tokio::pin!(woken);
            woken.as_mut().enable();
            {
                let line = self.line();
                if !line.paused || line.generation != generation {
                    return;
                }
            }
            woken.await;
        }
    }

    async fn run(self: Arc<Self>, generation: u64) {
        let name = self.name().to_owned();
        let mut cooled = 0;
        let mut unanswered = 0;
        let mut finished = 0;
        let mut retry: Vec<EthAddress> = Vec::new();
        let mut retrying = false;
        let mut note = None;

        'work: loop {
            self.resumed(generation).await;
            let Some(address) = self.next(generation, &mut retry, &mut retrying) else {
                break;
            };

            loop {
                match self.lookup(&address).await {
                    Answer::Labels(labels) => {
                        cooled = 0;
                        unanswered = 0;
                        self.remember(address, labels);
                        self.update(generation, |state| state.done += 1);
                        finished += 1;
                        if finished % SAVE_EVERY == 0 {
                            self.persist().await;
                        }
                        break;
                    }
                    Answer::Cooldown(cooldown) => {
                        cooled += 1;
                        if cooled >= COOLDOWNS_BEFORE_GIVING_UP {
                            note = Some(format!("{name} keeps rate limiting, stopped"));
                            self.give_up(generation, 1 + retry.len());
                            break 'work;
                        }
                        let waiting =
                            format!("{name} is rate limiting, waiting {}s", cooldown.as_secs());
                        self.update(generation, |state| state.note = Some(waiting));
                        self.pause(cooldown).await;
                    }
                    Answer::Rejected => {
                        self.reject();
                        note = Some(format!("{name} refused the API key, stopped"));
                        self.give_up(generation, 1 + retry.len());
                        break 'work;
                    }
                    Answer::Failed => {
                        unanswered += 1;
                        if retrying {
                            self.update(generation, |state| {
                                state.failed += 1;
                                state.done += 1;
                            });
                        } else {
                            retry.push(address);
                        }
                        if unanswered >= FAILURES_BEFORE_GIVING_UP {
                            note = Some(format!("{name} stopped answering, stopped"));
                            self.give_up(generation, retry.len());
                            break 'work;
                        }
                        break;
                    }
                }
            }
            self.limiter.speed_up().await;
        }

        self.persist().await;
        self.update(generation, |state| {
            state.running = false;
            state.paused = false;
            state.note = note;
        });
    }
}

#[async_trait::async_trait]
impl LabelProvider for OnlineLabels {
    fn source(&self) -> &str {
        self.shared.name()
    }

    async fn fetch_labels_for(
        &self,
        addresses: &[EthAddress],
    ) -> Result<HashMap<EthAddress, Vec<AddressLabel>>, io::Error> {
        let shared = &self.shared;
        let mut labels = shared.inner.fetch_labels_for(addresses).await?;

        let store = shared.store();
        for address in addresses {
            let Some(entry) = store.entries.get(address) else {
                continue;
            };
            let found = labels.entry(*address).or_default();
            for label in entry.labels(shared.name()) {
                if !found.contains(&label) {
                    found.push(label);
                }
            }
        }
        Ok(labels)
    }

    fn providers(&self) -> Vec<ProviderInfo> {
        let mut providers = self.shared.inner.providers();
        providers.push(ProviderInfo {
            name: self.shared.name().to_owned(),
            refetchable: true,
        });
        providers
    }

    fn stored(&self) -> Vec<StoredLabel> {
        let shared = &self.shared;
        let mut stored = shared.inner.stored();
        stored.extend(shared.store().entries.iter().flat_map(|(address, entry)| {
            entry.labels(shared.name()).map(|label| StoredLabel {
                address: *address,
                value: label.value().to_owned(),
                source: label.source().to_owned(),
                warning: label.is_warning(),
                fetched_at: Some(entry.at),
            })
        }));
        stored
    }

    async fn fetch(&self, request: FetchRequest) -> Result<RefetchProgress, RefetchError> {
        let shared = &self.shared;
        if let Some(name) = &request.provider
            && name != shared.name()
        {
            return shared.inner.fetch(request).await;
        }
        if request.provider.is_none() {
            match shared.inner.fetch(request.clone()).await {
                Ok(_) | Err(RefetchError::Unsupported(_)) => {}
            }
        }
        if shared.rejected.load(Ordering::Relaxed) {
            shared.state().note = Some(format!("{} refused the API key", shared.name()));
            return Ok(self.progress());
        }

        shared.enqueue(request.addresses, request.force);
        Ok(self.progress())
    }

    fn progress(&self) -> RefetchProgress {
        merged(self.shared.state().clone(), self.shared.inner.progress())
    }

    fn control(&self, control: QueueControl) {
        match control {
            QueueControl::Pause => self.shared.pause_queue(),
            QueueControl::Resume => self.shared.resume_queue(),
            QueueControl::Cancel => self.shared.cancel_queue(),
        }
        self.shared.inner.control(control);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;

    struct Nothing;

    #[async_trait::async_trait]
    impl LabelProvider for Nothing {
        fn source(&self) -> &str {
            "nothing"
        }

        async fn fetch_labels_for(
            &self,
            _addresses: &[EthAddress],
        ) -> Result<HashMap<EthAddress, Vec<AddressLabel>>, io::Error> {
            Ok(HashMap::new())
        }
    }

    #[derive(Clone, Copy)]
    enum Mood {
        Labeled,
        Empty,
        Refused,
        Silent,
    }

    struct Scripted {
        asked: AtomicUsize,
        mood: Mood,
    }

    #[async_trait::async_trait]
    impl LabelFetcher for Scripted {
        fn name(&self) -> &str {
            "scripted"
        }

        async fn fetch(&self, _address: &EthAddress) -> Answer {
            self.asked.fetch_add(1, Ordering::Relaxed);
            match self.mood {
                Mood::Labeled => Answer::Labels(vec!["Binance".to_owned()].into()),
                Mood::Empty => Answer::Labels(Found::default()),
                Mood::Refused => Answer::Rejected,
                Mood::Silent => Answer::Failed,
            }
        }
    }

    fn scripted(mood: Mood) -> Arc<Scripted> {
        Arc::new(Scripted {
            asked: AtomicUsize::new(0),
            mood,
        })
    }

    fn provider(fetcher: Arc<Scripted>, path: Option<PathBuf>) -> OnlineLabels {
        OnlineLabels::new(fetcher, 1000, path, Arc::new(Nothing))
    }

    fn addresses(count: u8) -> Vec<EthAddress> {
        (1..=count)
            .map(|byte| EthAddress::from([byte; 20]))
            .collect()
    }

    fn request(addresses: Vec<EthAddress>, force: bool) -> FetchRequest {
        FetchRequest {
            addresses,
            force,
            provider: None,
        }
    }

    async fn settle(provider: &OnlineLabels) -> RefetchProgress {
        for _ in 0..500 {
            if !provider.progress().running {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        provider.progress()
    }

    #[tokio::test]
    async fn reading_labels_never_asks_the_provider() {
        let fetcher = scripted(Mood::Labeled);
        let provider = provider(fetcher.clone(), None);
        let address = EthAddress::from([7; 20]);

        let labels = provider.fetch_labels_for(&[address]).await.expect("labels");
        assert!(labels.get(&address).is_none_or(Vec::is_empty));
        assert_eq!(fetcher.asked.load(Ordering::Relaxed), 0);
    }

    #[tokio::test]
    async fn new_addresses_are_asked_once_and_remembered_with_their_source() {
        let fetcher = scripted(Mood::Labeled);
        let provider = provider(fetcher.clone(), None);
        let wanted = addresses(3);

        provider
            .fetch(request(wanted.clone(), false))
            .await
            .expect("started");
        let done = settle(&provider).await;
        assert_eq!((done.total, done.done, done.failed), (3, 3, 0));

        provider
            .fetch(request(wanted.clone(), false))
            .await
            .expect("started");
        settle(&provider).await;
        assert_eq!(fetcher.asked.load(Ordering::Relaxed), 3);

        let labels = provider.fetch_labels_for(&wanted).await.expect("labels");
        assert_eq!(labels[&wanted[0]][0].source(), "scripted");
    }

    #[tokio::test]
    async fn forcing_asks_everything_again_even_the_empty_answers() {
        let fetcher = scripted(Mood::Empty);
        let provider = provider(fetcher.clone(), None);
        let wanted = addresses(4);

        provider
            .fetch(request(wanted.clone(), false))
            .await
            .expect("started");
        settle(&provider).await;
        assert_eq!(fetcher.asked.load(Ordering::Relaxed), 4);

        provider
            .fetch(request(wanted.clone(), false))
            .await
            .expect("started");
        settle(&provider).await;
        assert_eq!(fetcher.asked.load(Ordering::Relaxed), 4);

        provider
            .fetch(request(wanted, true))
            .await
            .expect("started");
        let done = settle(&provider).await;
        assert_eq!(fetcher.asked.load(Ordering::Relaxed), 8);
        assert_eq!((done.total, done.done), (4, 4));
    }

    #[tokio::test]
    async fn addresses_that_cannot_be_asked_are_counted() {
        let fetcher = scripted(Mood::Silent);
        let provider = provider(fetcher.clone(), None);

        provider
            .fetch(request(addresses(10), false))
            .await
            .expect("started");
        let done = settle(&provider).await;
        assert_eq!(done.total, 10);
        assert_eq!(done.done, 10);
        assert_eq!(done.failed, 10);
        assert!(done.note.is_some());
        assert!(provider.stored().is_empty());
    }

    #[tokio::test]
    async fn a_refused_key_stops_the_run_and_counts_the_rest() {
        let fetcher = scripted(Mood::Refused);
        let provider = provider(fetcher.clone(), None);

        provider
            .fetch(request(addresses(6), false))
            .await
            .expect("started");
        let done = settle(&provider).await;
        assert_eq!((done.total, done.done, done.failed), (6, 6, 6));
        assert_eq!(fetcher.asked.load(Ordering::Relaxed), 1);

        let again = provider
            .fetch(request(addresses(2), true))
            .await
            .expect("answered");
        assert!(!again.running);
        assert_eq!(fetcher.asked.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn a_paused_queue_waits_and_a_cancelled_one_drops_the_rest() {
        let fetcher = scripted(Mood::Labeled);
        let provider = provider(fetcher.clone(), None);

        provider
            .fetch(request(addresses(5), false))
            .await
            .expect("started");
        provider.control(QueueControl::Pause);
        tokio::time::sleep(Duration::from_millis(30)).await;
        let held = provider.progress();
        assert!(held.running && held.paused);
        assert_eq!(fetcher.asked.load(Ordering::Relaxed), 0);

        provider.control(QueueControl::Resume);
        assert_eq!(settle(&provider).await.done, 5);

        provider
            .fetch(request(addresses(5), true))
            .await
            .expect("started");
        provider.control(QueueControl::Pause);
        provider.control(QueueControl::Cancel);
        let stopped = provider.progress();
        assert!(!stopped.running && !stopped.paused);
        assert_eq!((stopped.done, stopped.total), (0, 0));

        provider
            .fetch(request(addresses(2), true))
            .await
            .expect("started");
        let again = settle(&provider).await;
        assert_eq!((again.done, again.total), (2, 2));
        assert_eq!(fetcher.asked.load(Ordering::Relaxed), 7);
    }

    #[tokio::test]
    async fn a_named_provider_nobody_serves_is_refused() {
        let provider = provider(scripted(Mood::Labeled), None);
        let refused = provider
            .fetch(FetchRequest {
                addresses: addresses(1),
                force: true,
                provider: Some("etherscan-json".to_owned()),
            })
            .await;
        assert!(matches!(refused, Err(RefetchError::Unsupported(_))));
    }

    struct Revised(Arc<Scripted>);

    #[async_trait::async_trait]
    impl LabelFetcher for Revised {
        fn name(&self) -> &str {
            "scripted"
        }

        fn revision(&self) -> u32 {
            1
        }

        async fn fetch(&self, address: &EthAddress) -> Answer {
            self.0.fetch(address).await
        }
    }

    #[tokio::test]
    async fn answers_of_an_older_revision_are_shown_until_they_are_asked_again() {
        let directory = std::env::temp_dir().join(format!("online-revision-{}", now()));
        let path = directory.join("scripted.json");
        let wanted = addresses(2);

        let first = provider(scripted(Mood::Empty), Some(path.clone()));
        first.shared.remember(wanted[0], Found::default());
        first
            .shared
            .remember(wanted[1], vec!["Binance".to_owned()].into());
        first.shared.persist().await;

        let fetcher = scripted(Mood::Empty);
        let second = OnlineLabels::new(
            Arc::new(Revised(fetcher.clone())),
            1000,
            Some(path),
            Arc::new(Nothing),
        );
        assert_eq!(second.stored().len(), 1);
        assert_eq!(second.refresh_outdated(), 2);
        settle(&second).await;
        assert_eq!(fetcher.asked.load(Ordering::Relaxed), 2);
        assert!(second.stored().is_empty());
        assert_eq!(second.refresh_outdated(), 0);
        second.fetch(request(wanted, false)).await.expect("started");
        settle(&second).await;
        assert_eq!(fetcher.asked.load(Ordering::Relaxed), 2);
        let _ = std::fs::remove_dir_all(directory);
    }

    #[tokio::test]
    async fn a_warning_is_served_apart_from_the_names_and_survives_a_restart() {
        let directory = std::env::temp_dir().join(format!("online-warnings-{}", now()));
        let path = directory.join("scripted.json");
        let address = EthAddress::from([9; 20]);

        let first = provider(scripted(Mood::Labeled), Some(path.clone()));
        let found = Found {
            labels: vec!["Shop".to_owned()],
            warnings: vec!["Suspicious".to_owned()],
        };
        first.shared.remember(address, found);
        first.shared.persist().await;

        let second = provider(scripted(Mood::Labeled), Some(path));
        let labels = second.fetch_labels_for(&[address]).await.expect("labels");
        let seen: Vec<(&str, bool)> = labels[&address]
            .iter()
            .map(|label| (label.value(), label.is_warning()))
            .collect();
        assert_eq!(seen, vec![("Shop", false), ("Suspicious", true)]);
        assert!(second.stored().iter().any(|label| label.warning));
        let _ = std::fs::remove_dir_all(directory);
    }

    #[tokio::test]
    async fn stored_labels_survive_a_restart() {
        let directory = std::env::temp_dir().join(format!("online-labels-{}", now()));
        let path = directory.join("scripted.json");
        let address = EthAddress::from([7; 20]);

        let first = provider(scripted(Mood::Labeled), Some(path.clone()));
        first
            .shared
            .remember(address, vec!["Binance".to_owned()].into());
        first.shared.persist().await;

        let fetcher = scripted(Mood::Labeled);
        let second = provider(fetcher.clone(), Some(path));
        let stored = second.stored();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].source, "scripted");
        assert!(stored[0].fetched_at.is_some());

        second
            .fetch(request(vec![address], false))
            .await
            .expect("answered");
        settle(&second).await;
        assert_eq!(fetcher.asked.load(Ordering::Relaxed), 0);
        let _ = std::fs::remove_dir_all(directory);
    }

    fn scratch(name: &str) -> PathBuf {
        let directory =
            std::env::temp_dir().join(format!("online-{name}-{}-{}", std::process::id(), now()));
        std::fs::create_dir_all(&directory).expect("a directory");
        directory.join("scripted.json")
    }

    fn discard(path: &Path) {
        if let Some(directory) = path.parent() {
            let _ = std::fs::remove_dir_all(directory);
        }
    }

    fn numbered(number: usize) -> EthAddress {
        let mut bytes = [0; 20];
        bytes[..8].copy_from_slice(&(number as u64).to_be_bytes());
        EthAddress::from(bytes)
    }

    fn named(name: &str) -> Found {
        vec![name.to_owned()].into()
    }

    fn known(provider: &OnlineLabels, address: EthAddress) -> Option<String> {
        let store = provider.shared.store();
        store.entries.get(&address)?.labels.first().cloned()
    }

    #[tokio::test]
    async fn a_file_of_the_old_format_is_read_and_only_appended_to() {
        let path = scratch("old");
        let address = EthAddress::from([7; 20]);
        let old = format!(r#"{{"{address}":{{"labels":["Binance"],"at":5}}}}"#);
        std::fs::write(&path, &old).expect("written");

        let first = provider(scripted(Mood::Labeled), Some(path.clone()));
        assert_eq!(known(&first, address).as_deref(), Some("Binance"));
        first.shared.remember(numbered(1), named("Kraken"));
        first.shared.persist().await;
        first.shared.remember(address, named("OKX"));
        first.shared.persist().await;
        first.shared.persist().await;

        assert_eq!(std::fs::read_to_string(&path).expect("kept"), old);
        let journal = std::fs::read_to_string(journal_of(&path)).expect("a journal");
        assert_eq!(journal.lines().count(), 2);

        let second = provider(scripted(Mood::Labeled), Some(path.clone()));
        assert_eq!(known(&second, address).as_deref(), Some("OKX"));
        assert_eq!(known(&second, numbered(1)).as_deref(), Some("Kraken"));
        discard(&path);
    }

    #[tokio::test]
    async fn a_torn_line_costs_only_itself() {
        let path = scratch("torn");
        let first = provider(scripted(Mood::Labeled), Some(path.clone()));
        first.shared.remember(numbered(1), named("Kraken"));
        first.shared.persist().await;
        let mut journal = std::fs::read(journal_of(&path)).expect("a journal");
        journal.extend_from_slice(b"{\"address\":\"0x00");
        std::fs::write(journal_of(&path), journal).expect("written");

        let second = provider(scripted(Mood::Labeled), Some(path.clone()));
        assert_eq!(known(&second, numbered(1)).as_deref(), Some("Kraken"));
        second.shared.remember(numbered(2), named("OKX"));
        second.shared.persist().await;

        let third = provider(scripted(Mood::Labeled), Some(path.clone()));
        assert_eq!(known(&third, numbered(1)).as_deref(), Some("Kraken"));
        assert_eq!(known(&third, numbered(2)).as_deref(), Some("OKX"));
        discard(&path);
    }

    #[tokio::test]
    async fn a_long_journal_is_folded_into_the_file() {
        let path = scratch("fold");
        let first = provider(scripted(Mood::Labeled), Some(path.clone()));
        for number in 0..COMPACT_AFTER {
            first.shared.remember(numbered(number), named("Kraken"));
        }
        first.shared.persist().await;
        assert!(!path.exists());
        let stale = std::fs::read(journal_of(&path)).expect("a journal");

        first.shared.remember(numbered(0), named("OKX"));
        first.shared.persist().await;
        assert!(path.exists());
        assert!(!journal_of(&path).exists());
        assert!(!path.with_extension("json.tmp").exists());

        let second = provider(scripted(Mood::Labeled), Some(path.clone()));
        assert_eq!(second.stored().len(), COMPACT_AFTER);
        assert_eq!(known(&second, numbered(0)).as_deref(), Some("OKX"));

        let mut leftover = stale;
        let line = Line {
            address: numbered(0).to_string(),
            entry: second.shared.store().entries[&numbered(0)].clone(),
        };
        leftover.extend(serde_json::to_vec(&line).expect("a line"));
        leftover.push(b'\n');
        std::fs::write(journal_of(&path), leftover).expect("written");
        let third = provider(scripted(Mood::Labeled), Some(path.clone()));
        assert_eq!(third.stored().len(), COMPACT_AFTER);
        assert_eq!(known(&third, numbered(0)).as_deref(), Some("OKX"));
        discard(&path);
    }

    #[tokio::test]
    async fn labels_that_could_not_be_saved_are_saved_next_time() {
        let path = scratch("retry");
        let blocker = journal_of(&path);
        std::fs::create_dir_all(&blocker).expect("a directory");
        let first = provider(scripted(Mood::Labeled), Some(path.clone()));
        first.shared.remember(numbered(1), named("Kraken"));
        first.shared.persist().await;
        assert_eq!(first.shared.store().unsaved.len(), 1);

        std::fs::remove_dir(&blocker).expect("removed");
        first.shared.persist().await;
        assert!(first.shared.store().unsaved.is_empty());

        let second = provider(scripted(Mood::Labeled), Some(path.clone()));
        assert_eq!(known(&second, numbered(1)).as_deref(), Some("Kraken"));
        discard(&path);
    }
}
