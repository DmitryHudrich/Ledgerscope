use std::{io, str::FromStr};

use application::account::{Member, Membership, StoreError, Team, TeamStore};
use domain::account::{TeamId, TeamName, TeamRole, UserId};
use sqlx::{AssertSqlSafe, Postgres, Transaction, postgres::PgRow};

use crate::{
    account::{PgAccounts, postgres::users::user_of},
    pg::{QueryExt, ResultExt, RowExt, corrupt},
};

fn team_of(row: &PgRow) -> Result<Team, io::Error> {
    let name: String = row.got("team_name")?;
    Ok(Team {
        id: TeamId::from_uuid(row.got("team_id")?),
        name: TeamName::parse(&name).map_err(|_| corrupt("team name"))?,
        created_at: row.got("team_created_at")?,
    })
}

fn membership_of(row: &PgRow) -> Result<Membership, io::Error> {
    let role: String = row.got("role")?;
    let members: i64 = row.got("members")?;
    Ok(Membership {
        team: team_of(row)?,
        role: TeamRole::from_str(&role).map_err(corrupt)?,
        members: usize::try_from(members).unwrap_or_default(),
    })
}

async fn lock_team(
    tx: &mut Transaction<'static, Postgres>,
    team: TeamId,
) -> Result<(), StoreError> {
    let found = sqlx::query("select id from teams where id = $1 for update")
        .bind(team.uuid())
        .fetch_optional(&mut **tx)
        .await
        .pg()?;
    if found.is_none() {
        return Err(StoreError::Conflict("the team is gone".to_owned()));
    }
    Ok(())
}

async fn keep_an_owner(
    tx: &mut Transaction<'static, Postgres>,
    team: TeamId,
) -> Result<(), StoreError> {
    let owners: i64 = sqlx::query_scalar(
        "select count(*) from team_members where team_id = $1 and role = 'owner'",
    )
    .bind(team.uuid())
    .fetch_one(&mut **tx)
    .await
    .pg()?;
    if owners == 0 {
        return Err(StoreError::Conflict(
            "the team needs at least one owner".to_owned(),
        ));
    }
    Ok(())
}

const MEMBERSHIP_SELECT: &str = "select t.id as team_id, t.name as team_name, t.created_at as team_created_at, m.role, \
     (select count(*) from team_members x where x.team_id = t.id) as members \
     from team_members m join teams t on t.id = m.team_id";

#[async_trait::async_trait]
impl TeamStore for PgAccounts {
    async fn insert(&self, team: &Team, owner: UserId) -> Result<(), StoreError> {
        let mut tx = self.begin().await?;
        sqlx::query("insert into teams (id, name, created_at) values ($1, $2, $3)")
            .bind(team.id.uuid())
            .bind(team.name.as_str())
            .bind(team.created_at)
            .run(&mut *tx)
            .await?;
        sqlx::query("insert into team_members (team_id, user_id, role, joined_at) values ($1, $2, 'owner', $3)")
            .bind(team.id.uuid())
            .bind(owner.uuid())
            .bind(team.created_at)
            .run(&mut *tx)
            .await?;
        tx.commit().await.pg()?;
        Ok(())
    }

    async fn directory(&self) -> Result<Vec<Team>, io::Error> {
        sqlx::query(
            "select t.id as team_id, t.name as team_name, t.created_at as team_created_at \
             from teams t order by lower(t.name), t.id",
        )
        .fetch_rows(&self.pool, team_of)
        .await
    }

    async fn memberships(&self, user: UserId) -> Result<Vec<Membership>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "{MEMBERSHIP_SELECT} where m.user_id = $1 order by lower(t.name), t.id"
        )))
        .bind(user.uuid())
        .fetch_rows(&self.pool, membership_of)
        .await
    }

    async fn membership(
        &self,
        team: TeamId,
        user: UserId,
    ) -> Result<Option<Membership>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "{MEMBERSHIP_SELECT} where m.user_id = $1 and m.team_id = $2"
        )))
        .bind(user.uuid())
        .bind(team.uuid())
        .fetch_row(&self.pool, membership_of)
        .await
    }

    async fn members(&self, team: TeamId) -> Result<Vec<Member>, io::Error> {
        sqlx::query(
            "select u.id, u.email, u.name, u.created_at, m.role, m.joined_at \
             from team_members m join users u on u.id = m.user_id where m.team_id = $1 \
             order by case m.role when 'owner' then 0 when 'admin' then 1 when 'editor' then 2 else 3 end, lower(u.name)",
        )
        .bind(team.uuid())
        .fetch_rows(&self.pool, |row| {
            let role: String = row.got("role")?;
            Ok(Member {
                user: user_of(row, "")?,
                role: TeamRole::from_str(&role).map_err(corrupt)?,
                joined_at: row.got("joined_at")?,
            })
        })
        .await
    }

    async fn add_member(
        &self,
        team: TeamId,
        user: UserId,
        role: TeamRole,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin().await?;
        sqlx::query("insert into team_members (team_id, user_id, role) values ($1, $2, $3)")
            .bind(team.uuid())
            .bind(user.uuid())
            .bind(role.as_str())
            .run_unique(&mut *tx, "this user is already in the team")
            .await?;
        sqlx::query(
            "delete from case_guests g using cases k \
             where k.id = g.case_id and k.owner_team_id = $1 and g.user_id = $2",
        )
        .bind(team.uuid())
        .bind(user.uuid())
        .run(&mut *tx)
        .await?;
        tx.commit().await.pg()?;
        Ok(())
    }

    async fn set_role(&self, team: TeamId, user: UserId, role: TeamRole) -> Result<(), StoreError> {
        let mut tx = self.begin().await?;
        lock_team(&mut tx, team).await?;
        let changed =
            sqlx::query("update team_members set role = $3 where team_id = $1 and user_id = $2")
                .bind(team.uuid())
                .bind(user.uuid())
                .bind(role.as_str())
                .run(&mut *tx)
                .await?;
        if changed == 0 {
            return Err(StoreError::Conflict(
                "this user is not in the team".to_owned(),
            ));
        }
        keep_an_owner(&mut tx, team).await?;
        tx.commit().await.pg()?;
        Ok(())
    }

    async fn remove_member(&self, team: TeamId, user: UserId) -> Result<(), StoreError> {
        let mut tx = self.begin().await?;
        lock_team(&mut tx, team).await?;
        let removed = sqlx::query("delete from team_members where team_id = $1 and user_id = $2")
            .bind(team.uuid())
            .bind(user.uuid())
            .run(&mut *tx)
            .await?;
        if removed == 0 {
            return Err(StoreError::Conflict(
                "this user is not in the team".to_owned(),
            ));
        }
        keep_an_owner(&mut tx, team).await?;
        tx.commit().await.pg()?;
        Ok(())
    }

    async fn rename(&self, team: TeamId, name: &TeamName) -> Result<(), io::Error> {
        sqlx::query("update teams set name = $2 where id = $1")
            .bind(team.uuid())
            .bind(name.as_str())
            .run(&self.pool)
            .await?;
        Ok(())
    }

    async fn delete(&self, team: TeamId) -> Result<(), io::Error> {
        sqlx::query("delete from teams where id = $1")
            .bind(team.uuid())
            .run(&self.pool)
            .await?;
        Ok(())
    }
}
