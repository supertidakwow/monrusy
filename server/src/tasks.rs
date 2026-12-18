//! Antrean tugas dengan konfirmasi admin dan pengambilan atomik.

use super::*;
use crate::management::Origin;
use sqlx::SqliteConnection;

/// Catat pelaku, mesin, dan tindakan dalam transaksi terkait.
pub async fn audit(c: &mut SqliteConnection, admin: i64, host: &str, event: &str) -> Result<()> {
    sqlx::query("INSERT INTO audit VALUES(?,?,?,?)")
        .bind(now())
        .bind(admin)
        .bind(host)
        .bind(event)
        .execute(c)
        .await?;
    Ok(())
}

/// Cocokkan token agen dengan ID mesin pada rute.
fn auth(app: &App, h: &HeaderMap, id: &str) -> Result<(), Code> {
    let key = app.cfg.agents.get(id).ok_or(Code::UNAUTHORIZED)?;
    if !authorized(h, &format!("Bearer {key}")) {
        return Err(Code::UNAUTHORIZED);
    }
    Ok(())
}

/// Serahkan satu tugas siap jalan atau balas 204 jika antrean kosong.
pub async fn claim(
    State(app): State<Shared>,
    Path(host): Path<String>,
    h: HeaderMap,
) -> Result<Response, Code> {
    auth(&app, &h, &host)?;
    match app.take(&host).await.map_err(internal)? {
        Some(t) => Ok(Json(t).into_response()),
        None => Ok(Code::NO_CONTENT.into_response()),
    }
}

/// Periksa ukuran dan kepemilikan laporan sebelum menerima hasil.
pub async fn result(
    State(app): State<Shared>,
    Path(host): Path<String>,
    h: HeaderMap,
    Json(r): Json<Report>,
) -> Result<Code, Code> {
    auth(&app, &h, &host)?;
    if r.result.len() > 16000 {
        return Err(Code::BAD_REQUEST);
    }
    if app.finish(&host, r).await.map_err(internal)? {
        Ok(Code::NO_CONTENT)
    } else {
        Err(Code::CONFLICT)
    }
}
impl App {
    /// Tahan permintaan restart hingga disetujui. Tugas baca langsung siap.
    pub(super) async fn queue(
        &self,
        origin: Origin<'_>,
        host: &str,
        action: Action,
    ) -> Result<String> {
        let admin = origin.admin;
        let pending = action.requires_confirmation();
        let json = serde_json::to_string(&action)?;
        let mut tx = self.db.begin().await?;
        let id: String = sqlx::query_scalar(
            "INSERT INTO tasks(host,admin,action,expires,state) VALUES(?,?,?,?,?) RETURNING id",
        )
        .bind(host)
        .bind(admin)
        .bind(&json)
        .bind(now() + 60)
        .bind(if pending { "pending" } else { "ready" })
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO task_routes(task,channel,expires) VALUES(?,?,?)")
            .bind(&id)
            .bind(origin.channel)
            .bind(now() + 300)
            .execute(&mut *tx)
            .await?;
        audit(
            &mut tx,
            admin,
            host,
            &format!("request {} {json}", origin.channel),
        )
        .await?;
        tx.commit().await?;
        Ok(id)
    }
    /// Gunakan keputusan admin peminta sekali sebelum batas 60 detik.
    pub(super) async fn confirm(
        &self,
        origin: Origin<'_>,
        id: &str,
        yes: bool,
    ) -> Result<Option<String>> {
        let admin = origin.admin;
        let mut tx = self.db.begin().await?;
        let host: Option<String> = sqlx::query_scalar(
            "UPDATE tasks SET state=?,expires=?
 WHERE id=? AND admin=? AND state='pending' AND expires>? AND id IN (SELECT task FROM task_routes WHERE channel=?) RETURNING host",
        )
        .bind(if yes { "ready" } else { "cancelled" })
        .bind(now() + 60)
        .bind(id)
        .bind(admin)
        .bind(now())
        .bind(origin.channel)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(h) = &host {
            audit(
                &mut tx,
                admin,
                h,
                &format!("{} {id}", if yes { "confirm" } else { "cancel" }),
            )
            .await?;
        }
        tx.commit().await?;
        Ok(host)
    }
    /// Tandai satu tugas sebagai diambil dalam kueri yang sama dengan pembacaan.
    pub async fn take(&self, host: &str) -> Result<Option<Task>> {
        // Klaim dan baca dalam satu pernyataan agar dua pekerja tidak mendapat tugas yang sama.
        let row: Option<(String, String, i64)> = sqlx::query_as(
            "UPDATE tasks SET state='claimed' WHERE rowid=(
 SELECT rowid FROM tasks WHERE host=? AND state='ready' AND expires>?
 ORDER BY rowid LIMIT 1) RETURNING id,action,expires",
        )
        .bind(host)
        .bind(now())
        .fetch_optional(&self.db)
        .await?;
        row.map(|(id, json, expires)| {
            Ok(Task {
                id,
                action: serde_json::from_str(&json)?,
                host: host.into(),
                expires,
            })
        })
        .transpose()
    }
    /// Terima hasil sekali dan kirim hanya ke channel peminta.
    pub async fn finish(&self, host: &str, report: Report) -> Result<bool> {
        let mut tx = self.db.begin().await?;
        let owner: Option<(i64, String)> = sqlx::query_as(
            "UPDATE tasks SET state='done'
 WHERE host=? AND id=? AND state='claimed' AND expires+40>? RETURNING admin,action",
        )
        .bind(host)
        .bind(&report.id)
        .bind(now())
        .fetch_optional(&mut *tx)
        .await?;
        let Some((admin, action)) = owner else {
            return Ok(false);
        };
        let requested: Action = serde_json::from_str(&action)?;
        let private = matches!(requested, Action::ContainerLogs { .. });
        let summary = if private {
            "[log privat]".into()
        } else {
            report.result.chars().take(120).collect::<String>()
        };
        audit(
            &mut tx,
            admin,
            host,
            &format!("result {action} · {summary}"),
        )
        .await?;
        let title = match requested.container() {
            Some((name, _)) => format!("Docker {name}"),
            None => action,
        };
        let message = format!("{host} · {title}\n{}", report.result);
        let routed = route_reply(&mut tx, &report.id, &message, now()).await?;
        // Tugas lama tanpa rute hanya boleh meneruskan hasil nonprivat.
        if !routed && requested.container().is_none() {
            sqlx::query("INSERT INTO notifications VALUES(?,?)")
                .bind(message)
                .bind(now())
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(true)
    }
    /// Kerjakan antrean standalone dengan izin mesin setempat.
    pub async fn local_worker(&self, host: &str) -> Result<()> {
        while let Some(t) = self.take(host).await? {
            let result =
                monrusy_agent::execute_configured(&t.action, &self.cfg.services, &self.cfg.docker)
                    .await;
            self.finish(host, Report { id: t.id, result }).await?;
        }
        Ok(())
    }
}

/// Simpan balasan sementara sampai dikirim atau kedaluwarsa.
pub(super) async fn route_reply(
    db: &mut SqliteConnection,
    task: &str,
    text: &str,
    at: i64,
) -> Result<bool> {
    let changed = sqlx::query("UPDATE task_routes SET reply=?, expires=? WHERE task=?")
        .bind(text)
        .bind(at + 300)
        .bind(task)
        .execute(db)
        .await?;
    Ok(changed.rows_affected() > 0)
}

/// Laporkan heartbeat hanya kepada agen pemilik token.
pub async fn status(
    State(app): State<Shared>,
    Path(host): Path<String>,
    h: HeaderMap,
) -> Result<Json<serde_json::Value>, Code> {
    auth(&app, &h, &host)?;
    let last: Option<i64> = sqlx::query_scalar("SELECT last FROM hosts WHERE id=?")
        .bind(&host)
        .fetch_optional(&app.db)
        .await
        .map_err(|e| internal(e.into()))?;
    let online = last.is_some_and(|at| now() - at < app.cfg.rules.offline_seconds);
    Ok(Json(json!({"last":last,"online":online})))
}
