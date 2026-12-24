//! The mailbox at Cloudflare: its rules, with D1 for the tables and R2 for the pieces of files. It passes pieces on
//! without looking at them, as it only has 10 ms of a processor for each request.

use anyhow::{Context as _, Result, anyhow, bail};
use data_encoding::{BASE64URL_NOPAD, HEXLOWER_PERMISSIVE};
use earlybird_mailbox::{Answer, Fingerprint, Limits, Rules, Shelf, Signed, Table, Value};
use worker::wasm_bindgen::JsValue;
use worker::{
    Bucket, Context, D1Database, D1PreparedStatement, Date, Env, Method, Request, Response, ResponseBody,
    ScheduleContext, ScheduledEvent, console_error, event,
};

/// Has what is asked, signed, while the body is a piece.
const ASKED: &str = "x-earlybird";
/// Instead of a piece comes an answer.
const NO_PIECE: u16 = 409;
/// The longest thing asked: a parcel of messages for many people.
const MAX_ASK: usize = 400 * 1024;
/// Whose fingerprint lets others in. Without it, nothing is taken.
const OWNER: &str = "OWNER";
/// Instead of a key, when it is tried out on one's own computer.
const EVERYONE: &str = "everyone";

struct Tables(D1Database);

/// Without R2 there are messages, and no files.
struct Pieces(Option<Bucket>);

/// A piece on its way in or out, which is only passed on.
enum Piece {
    In(worker::web_sys::ReadableStream),
    Out(ResponseBody),
}

fn wrong(error: worker::Error) -> anyhow::Error {
    anyhow!("{error}")
}

impl Tables {
    fn ready(&self, sql: &str, values: &[Value]) -> Result<D1PreparedStatement> {
        let values = values.iter().map(|value| match value {
            Value::Number(number) => JsValue::from_f64(*number as f64),
            Value::Text(text) => JsValue::from_str(text),
        });
        self.0.prepare(sql).bind(&values.collect::<Vec<_>>()).map_err(wrong)
    }
}

impl Table for Tables {
    async fn rows(&self, sql: &str, values: &[Value]) -> Result<Vec<Vec<Value>>> {
        let rows = self.ready(sql, values)?.raw_js_value().await.map_err(wrong)?;
        let value = |value: JsValue| match value.as_f64() {
            Some(number) => Value::Number(number as i64),
            None => Value::Text(value.as_string().unwrap_or_default()),
        };
        Ok(rows.into_iter().map(|row| worker::js_sys::Array::from(&row).iter().map(value).collect()).collect())
    }

    async fn change(&self, all: Vec<(&str, Vec<Value>)>) -> Result<()> {
        let all = all.iter().map(|(sql, values)| self.ready(sql, values)).collect::<Result<_>>()?;
        // Either all of them happen, or none.
        for result in self.0.batch(all).await.map_err(wrong)? {
            if let Some(error) = result.error() {
                bail!("{error}");
            }
        }
        Ok(())
    }
}

impl Shelf for Pieces {
    type Body = Piece;

    async fn put(&self, name: &str, body: Piece, bytes: u32, sha256: [u8; 32]) -> Result<bool> {
        let (Some(bucket), Piece::In(body)) = (&self.0, body) else { bail!("there is no room for files") };
        match bucket.put(name, body).sha256(sha256).execute().await {
            Ok(Some(kept)) if kept.size() == u64::from(bytes) => Ok(true),
            Ok(_) => {
                bucket.delete(name).await.map_err(wrong)?;
                Ok(false)
            }
            // R2 compares the hash by itself.
            Err(error) if error.to_string().to_lowercase().contains("checksum") => Ok(false),
            Err(error) => Err(wrong(error)),
        }
    }

    async fn get(&self, name: &str) -> Result<Option<Piece>> {
        let Some(bucket) = &self.0 else { return Ok(None) };
        let Some(kept) = bucket.get(name).execute().await.map_err(wrong)? else { return Ok(None) };
        let body = kept.body().context("a piece without anything in it")?;
        Ok(Some(Piece::Out(body.response_body().map_err(wrong)?)))
    }

    async fn remove(&self, names: Vec<String>) -> Result<()> {
        match &self.0 {
            Some(bucket) => bucket.delete_multiple(names).await.map_err(wrong),
            None => Ok(()),
        }
    }
}

fn mailbox(env: &Env) -> Result<Rules<Tables, Pieces>> {
    let owner = env.var(OWNER).map_err(|_| anyhow!("nobody owns this mailbox yet"))?.to_string();
    let owner: Option<Fingerprint> = match owner.trim() {
        EVERYONE => None,
        key => {
            let key = HEXLOWER_PERMISSIVE.decode(key.as_bytes()).ok().and_then(|key| key.try_into().ok());
            Some(key.context("OWNER has to be a key fingerprint: 32 letters and digits")?)
        }
    };
    let pieces = Pieces(env.bucket("PIECES").ok());
    let mut limits = Limits::default();
    if pieces.0.is_none() {
        limits.files = 0;
    }
    Ok(Rules { table: Tables(env.d1("TABLES").map_err(wrong)?), shelf: pieces, limits, owner })
}

fn answer(answer: &Answer) -> Result<Response> {
    Response::from_bytes(postcard::to_stdvec(answer)?).map_err(wrong)
}

async fn reply(request: &mut Request, env: &Env) -> Result<Response> {
    let status = |text: &str, status| Response::error(text, status).map_err(wrong);
    if request.method() != Method::Post {
        return status("This is where Earlybird leaves things for friends who are away.", 404);
    }
    let (path, now) = (request.path(), Date::now().as_millis());
    let mailbox = mailbox(env)?;
    if path == "/put" {
        let asked = request.headers().get(ASKED).map_err(wrong)?;
        let asked = asked.and_then(|asked| BASE64URL_NOPAD.decode(asked.as_bytes()).ok());
        let signed = asked.and_then(|asked| postcard::from_bytes::<Signed>(&asked).ok());
        let (Some(signed), Some(body)) = (signed, request.inner().body()) else { return status("Not a piece", 400) };
        return answer(&mailbox.take(&signed, Piece::In(body), now).await?);
    }
    if !matches!(path.as_str(), "/ask" | "/get") {
        return status("Not found", 404);
    }
    let length = request.headers().get("content-length").map_err(wrong)?.and_then(|length| length.parse().ok());
    if length.is_none_or(|length: usize| length > MAX_ASK) {
        return status("Too long", 413);
    }
    let Ok(signed) = postcard::from_bytes::<Signed>(&request.bytes().await.map_err(wrong)?) else {
        return status("Not a question", 400);
    };
    if path == "/ask" {
        return answer(&mailbox.ask(&signed, now).await?);
    }
    match mailbox.hand_out(&signed, now).await? {
        Ok(Piece::Out(body)) => Response::from_body(body).map_err(wrong),
        Ok(Piece::In(_)) => bail!("a piece came back"),
        Err(other) => Ok(answer(&other)?.with_status(NO_PIECE)),
    }
}

#[event(fetch)]
async fn fetch(mut request: Request, env: Env, _: Context) -> worker::Result<Response> {
    match reply(&mut request, &env).await {
        Ok(response) => Ok(response),
        Err(error) => {
            // The next one finds its tables.
            if format!("{error:#}").contains("no such table")
                && let Ok(mailbox) = mailbox(&env)
                && let Err(error) = mailbox.set_up().await
            {
                console_error!("cannot make the tables: {error:#}");
            }
            console_error!("{error:#}");
            Response::error("Try again later", 503)
        }
    }
}

#[event(scheduled)]
async fn scheduled(_: ScheduledEvent, env: Env, _: ScheduleContext) {
    let tidy = async {
        let mailbox = mailbox(&env)?;
        mailbox.set_up().await?;
        for _ in 0..10 {
            if !mailbox.tidy(Date::now().as_millis()).await? {
                break;
            }
        }
        anyhow::Ok(())
    };
    if let Err(error) = tidy.await {
        console_error!("could not clear away what is old: {error:#}");
    }
}
