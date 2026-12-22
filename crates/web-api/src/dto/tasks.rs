use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use adapters::eth::{BackfillStatus, NodeScan, SurveyProgress};
use application::{account::Discovery, eth::RefetchProgress};

#[derive(Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TaskKind {
    Labels,
    Nodes,
    Discovery,
    Backfill,
    Survey,
}

#[derive(Clone, Copy, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum StoppableKind {
    Backfill,
    Nodes,
    Survey,
    Scan,
    Build,
}

#[derive(Serialize, ToSchema)]
pub struct TaskResponse {
    kind: TaskKind,
    chain_id: u64,
    running: bool,
    paused: bool,
    done: usize,
    total: usize,
    failed: usize,
    found: Option<usize>,
    provider: Option<String>,
    note: Option<String>,
}

impl TaskResponse {
    pub fn labels(chain_id: u64, progress: RefetchProgress) -> Self {
        Self {
            kind: TaskKind::Labels,
            chain_id,
            running: progress.running,
            paused: progress.paused,
            done: progress.done,
            total: progress.total,
            failed: progress.failed,
            found: None,
            provider: progress.provider,
            note: progress.note,
        }
    }

    pub fn nodes(chain_id: u64, scan: NodeScan) -> Self {
        Self {
            kind: TaskKind::Nodes,
            chain_id,
            running: true,
            paused: false,
            done: scan.probed,
            total: scan.total,
            failed: 0,
            found: None,
            provider: None,
            note: None,
        }
    }

    pub fn backfill(chain_id: u64, status: BackfillStatus) -> Self {
        let narrowed = |value: u64| usize::try_from(value).unwrap_or(usize::MAX);
        Self {
            kind: TaskKind::Backfill,
            chain_id,
            running: status.running,
            paused: false,
            done: narrowed(status.done),
            total: narrowed(status.total),
            failed: narrowed(status.failed),
            found: None,
            provider: None,
            note: status.note.or(status.problem.filter(|_| status.failed > 0)),
        }
    }

    pub fn survey(chain_id: u64, progress: SurveyProgress) -> Self {
        Self {
            kind: TaskKind::Survey,
            chain_id,
            running: progress.running,
            paused: false,
            done: progress.done,
            total: progress.total,
            failed: 0,
            found: None,
            provider: None,
            note: None,
        }
    }

    pub fn discovery(chain_id: u64, job: Discovery) -> Self {
        Self {
            kind: TaskKind::Discovery,
            chain_id,
            running: job.running,
            paused: false,
            done: job.probed,
            total: job.total,
            failed: 0,
            found: Some(job.found.len()),
            provider: None,
            note: job.error,
        }
    }
}
