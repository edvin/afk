//! What an agent's own files say of how it runs: its model, how much is in its context, what it has used. They're the
//! agent's, and change with its versions: what isn't found is left out, never guessed.

use crate::{accounts, keys, spec::Status};
use serde::Serialize;
use serde_json::Value;
use std::{collections::HashMap, fs::File, io::{BufRead, BufReader, Read, Seek, SeekFrom}, path::{Path, PathBuf}};

/// Reads on from where it was in a conversation's file.
#[derive(Default)]
pub struct Reader { file: PathBuf, at: u64 }

/// More than this isn't gone through at once: what matters is what's last.
const MOST: u64 = 16 << 20;

impl Reader {
    /// What's new in the file, put in the status. A conversation that's begun anew begins with nothing.
    pub fn read(&mut self, file: Option<&Path>, st: &mut Status) {
        let Some(p) = file else { return };
        let Ok(mut f) = File::open(p) else { return };
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        if p != self.file || len < self.at { *self = Reader { file: p.into(), at: 0 }; none(st) }
        if len == self.at { return }
        let from = self.at.max(len.saturating_sub(MOST));
        let mut b = vec![];
        if f.seek(SeekFrom::Start(from)).is_err() || f.take(len - from).read_to_end(&mut b).is_err() { return }
        // Up to the last whole line; from the first one, when some was left out.
        let Some(end) = b.iter().rposition(|c| *c == b'\n') else { return };
        let start = if from > self.at { b.iter().position(|c| *c == b'\n').map_or(0, |i| i + 1) } else { 0 };
        self.at = from + end as u64 + 1;
        for l in b[start.min(end)..end].split(|c| *c == b'\n') { if let Some(d) = parsed(&st.kind, l) { take(&d, st) } }
    }
}

pub fn none(st: &mut Status) { (st.model, st.effort, st.context, st.window, st.trouble, st.trouble_at) = Default::default() }

/// A line that may say something of this; most don't, and are long.
fn parsed(kind: &str, l: &[u8]) -> Option<Value> {
    let s = std::str::from_utf8(l).ok()?;
    let any: &[&str] = if kind == "claude" { &["\"usage\"", "\"compact_boundary\"", "\"turn_duration\""] } else { &["\"token_count\"", "\"turn_context\"", "\"compacted\"", "\"task_complete\"", "\"turn_aborted\""] };
    if any.iter().any(|x| s.contains(x)) { serde_json::from_str(s).ok() } else { None }
}

fn n(v: &Value) -> u64 { v.as_u64().unwrap_or(0) }

fn take(d: &Value, st: &mut Status) {
    let p = &d["payload"];
    match (st.kind.as_str(), d["type"].as_str().unwrap_or("")) {
        ("claude", "assistant") if d["isSidechain"] != true => {
            let (m, u) = (&d["message"], &d["message"]["usage"]);
            // What Claude Code writes itself (an error, say) is by no model.
            if d["isApiErrorMessage"] == true { trouble(st, match d["error"].as_str().unwrap_or("") { "billing_error" => keys::CREDIT, "authentication_failed" => keys::REFUSED, _ => "" }, &d["timestamp"]) }
            let Some(model) = m["model"].as_str().filter(|m| !m.starts_with('<')) else { return };
            st.model = model.into();
            trouble(st, "", &Value::Null);
            st.effort = d["effort"].as_str().unwrap_or("").into();
            st.context = ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens", "output_tokens"].iter().map(|k| n(&u[k])).sum();
        }
        ("claude", "system") if d["subtype"] == "compact_boundary" => st.context = n(&d["compactMetadata"]["postTokens"]),
        ("codex", "turn_context") => { if let Some(m) = p["model"].as_str() { st.model = m.into(); st.effort = p["effort"].as_str().unwrap_or("").into() } }
        ("codex", "event_msg") if p["type"] == "token_count" && p["info"].is_object() => {
            st.context = n(&p["info"]["last_token_usage"]["total_tokens"]);
            st.window = n(&p["info"]["model_context_window"]);
        }
        ("codex", "event_msg") if p["type"] == "task_complete" => {
            let e = &p["error"]["codex_error_info"];
            trouble(st, if e == "usage_limit_exceeded" { keys::CREDIT } else if e.as_object().is_some_and(|o| o.values().any(|v| v["http_status_code"] == 401)) { keys::REFUSED } else { "" }, &d["timestamp"])
        }
        // How much is left is known with its next answer.
        ("codex", "compacted") => st.context = 0,
        _ => {}
    }
}

fn trouble(st: &mut Status, what: &str, at: &Value) { (st.trouble, st.trouble_at) = (what.into(), at.as_str().and_then(accounts::when).unwrap_or(0)) }

/// The whole conversation, added up.
#[derive(Default, Serialize, Debug, PartialEq)]
pub struct Totals {
    pub turns: u64,
    /// Time spent on them, in ms.
    pub worked: u64,
    pub compacted: u64,
    /// Tokens: read anew, read from the cache, and written.
    pub input: u64,
    pub cached: u64,
    pub output: u64,
}

pub fn totals(kind: &str, file: &Path) -> std::io::Result<Totals> {
    let mut t = Totals::default();
    // An answer has a line for each part of it, all with what the whole of it took.
    let mut answers: HashMap<String, [u64; 3]> = HashMap::new();
    let mut f = BufReader::with_capacity(1 << 20, File::open(file)?);
    let mut l = vec![];
    while { l.clear(); f.read_until(b'\n', &mut l)? > 0 } {
        let Some(d) = parsed(kind, &l) else { continue };
        let p = &d["payload"];
        match (kind, d["type"].as_str().unwrap_or("")) {
            ("claude", "assistant") => {
                let u = &d["message"]["usage"];
                if let Some(id) = d["message"]["id"].as_str() { answers.insert(id.into(), [n(&u["input_tokens"]) + n(&u["cache_creation_input_tokens"]), n(&u["cache_read_input_tokens"]), n(&u["output_tokens"])]); }
            }
            ("claude", "system") if d["subtype"] == "compact_boundary" => t.compacted += 1,
            ("claude", "system") if d["subtype"] == "turn_duration" => { t.turns += 1; t.worked += n(&d["durationMs"]) }
            ("codex", "compacted") => t.compacted += 1,
            ("codex", "event_msg") => match p["type"].as_str().unwrap_or("") {
                "task_complete" | "turn_aborted" => { t.turns += 1; t.worked += n(&p["duration_ms"]) }
                "token_count" if p["info"].is_object() => {
                    let u = &p["info"]["total_token_usage"];
                    (t.cached, t.output) = (n(&u["cached_input_tokens"]), n(&u["output_tokens"]));
                    t.input = n(&u["input_tokens"]).saturating_sub(t.cached);
                }
                _ => {}
            },
            _ => {}
        }
    }
    for [i, c, o] in answers.into_values() { t.input += i; t.cached += c; t.output += o }
    Ok(t)
}

/// 950, 53k, 1.2M.
pub fn count(n: u64) -> String { match n { 0..=999 => n.to_string(), 1000..=999_499 => format!("{}k", (n + 500) / 1000), _ => format!("{:.1}M", n as f64 / 1e6) } }

/// How full its context is, when it says how much there's room for.
pub fn percent(s: &Status) -> Option<u64> { (s.window > 0 && s.context > 0).then(|| (s.context * 100 / s.window).min(100)) }
pub fn context(s: &Status) -> String { percent(s).map(|p| format!("{p}%")).unwrap_or_else(|| if s.context > 0 { count(s.context) } else { String::new() }) }

/// claude-opus-5-6 as opus 5.6; others by the name they have.
pub fn model(m: &str) -> String {
    let Some(r) = m.strip_prefix("claude-") else { return m.into() };
    let mut p: Vec<&str> = r.split('-').collect();
    if p.last().is_some_and(|x| x.len() == 8 && x.bytes().all(|b| b.is_ascii_digit())) { p.pop(); }
    let num = p.iter().rev().take_while(|x| x.bytes().all(|b| b.is_ascii_digit())).count();
    let (name, v) = p.split_at(p.len() - num);
    [name.join("-"), v.join(".")].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn names_and_counts() {
        for (a, b) in [("claude-opus-5-6", "opus 5.6"), ("claude-haiku-5-5-20260101", "haiku 5.5"), ("gpt-6.3-astra", "gpt-6.3-astra"), ("claude-next", "next"), ("", "")] { assert_eq!(model(a), b) }
        for (a, b) in [(950, "950"), (53_400, "53k"), (999_499, "999k"), (999_500, "1.0M"), (1_240_000, "1.2M")] { assert_eq!(count(a), b) }
    }

    fn file(name: &str) -> PathBuf { std::env::temp_dir().join(format!("afk-facts-{}-{name}", std::process::id())) }

    #[test]
    fn claude() {
        let p = file("c");
        let answer = |id: &str, n: u64, side: bool| format!("{{\"type\":\"assistant\",\"isSidechain\":{side},\"effort\":\"high\",\"message\":{{\"id\":\"{id}\",\"model\":\"claude-opus-5-6\",\"usage\":{{\"input_tokens\":2,\"cache_creation_input_tokens\":98,\"cache_read_input_tokens\":{n},\"output_tokens\":10}}}}}}\n");
        std::fs::write(&p, answer("a", 1000, false) + &answer("a", 1000, false) + &answer("b", 9, true)).unwrap();
        let (mut r, mut s) = (Reader::default(), Status { kind: "claude".into(), ..Default::default() });
        r.read(Some(&p), &mut s);
        assert_eq!((s.model.as_str(), s.effort.as_str(), s.context, percent(&s)), ("claude-opus-5-6", "high", 1110, None));
        // Half a line is waited for.
        let mut f = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
        let next = answer("c", 2000, false);
        f.write_all(&next.as_bytes()[..50]).unwrap();
        r.read(Some(&p), &mut s);
        assert_eq!(s.context, 1110);
        f.write_all(&next.as_bytes()[50..]).unwrap();
        r.read(Some(&p), &mut s);
        assert_eq!(s.context, 2110);
        f.write_all(b"{\"type\":\"system\",\"subtype\":\"compact_boundary\",\"compactMetadata\":{\"postTokens\":300}}\n{\"type\":\"system\",\"subtype\":\"turn_duration\",\"durationMs\":5000}\nnot json \"usage\"\n{\"type\":\"assistant\",\"message\":{\"model\":\"<synthetic>\",\"usage\":{\"input_tokens\":0}}}\n").unwrap();
        r.read(Some(&p), &mut s);
        assert_eq!((s.context, s.model.as_str()), (300, "claude-opus-5-6"));
        // As Claude Code 2.1.358 puts it.
        for (e, is) in [("billing_error", "no credit"), ("authentication_failed", "key refused"), ("overloaded", "")] {
            f.write_all(format!("{{\"type\":\"assistant\",\"timestamp\":\"2026-12-31T12:02:10.523Z\",\"error\":\"{e}\",\"isApiErrorMessage\":true,\"message\":{{\"model\":\"<synthetic>\",\"usage\":{{\"input_tokens\":0}}}}}}\n").as_bytes()).unwrap();
            r.read(Some(&p), &mut s);
            assert_eq!((s.trouble.as_str(), s.trouble_at), (is, 1798718530));
        }
        assert_eq!(totals("claude", &p).unwrap(), Totals { turns: 1, worked: 5000, compacted: 1, input: 300, cached: 3009, output: 30 });
        // Another conversation begins with nothing.
        std::fs::write(&p, "{}\n").unwrap();
        r.read(Some(&p), &mut s);
        assert_eq!((s.context, s.model.as_str()), (0, ""));
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn codex() {
        let p = file("x");
        std::fs::write(&p, "{\"type\":\"turn_context\",\"payload\":{\"model\":\"gpt-6.3-astra\",\"effort\":\"medium\"}}\n{\"type\":\"event_msg\",\"payload\":{\"type\":\"token_count\",\"info\":{\"total_token_usage\":{\"input_tokens\":500,\"cached_input_tokens\":400,\"output_tokens\":20},\"last_token_usage\":{\"total_tokens\":64600},\"model_context_window\":258400}}}\n{\"type\":\"event_msg\",\"payload\":{\"type\":\"token_count\",\"info\":null}}\n{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_complete\",\"duration_ms\":1500}}\n").unwrap();
        let (mut r, mut s) = (Reader::default(), Status { kind: "codex".into(), ..Default::default() });
        r.read(Some(&p), &mut s);
        assert_eq!((s.model.as_str(), s.effort.as_str(), context(&s).as_str()), ("gpt-6.3-astra", "medium", "25%"));
        // As Codex 0.178 puts it.
        for (e, is) in [("\"usage_limit_exceeded\"", "no credit"), ("{\"http_connection_failed\":{\"http_status_code\":401}}", "key refused"), ("null", "")] {
            let mut d = Status { kind: "codex".into(), ..Default::default() };
            take(&serde_json::from_str(&format!("{{\"type\":\"event_msg\",\"timestamp\":\"2026-12-31T12:02:10Z\",\"payload\":{{\"type\":\"task_complete\",\"error\":{{\"codex_error_info\":{e}}}}}}}")).unwrap(), &mut d);
            assert_eq!(d.trouble, is);
        }
        assert_eq!(totals("codex", &p).unwrap(), Totals { turns: 1, worked: 1500, compacted: 0, input: 100, cached: 400, output: 20 });
        let _ = std::fs::remove_file(p);
    }
}
