//! Calendar link: the user's Outlook calendar, read from its published ICS
//! link (Outlook on the web → Settings → Calendar → Shared calendars →
//! Publish a calendar). When a meeting recording starts, the event happening
//! now gives the meeting its title, a hint for whisper (subject, attendee
//! names, a bit of the description) and names to offer when naming speakers.
//!
//! The link is a secret (anyone holding it can read the calendar), so it's
//! kept in the DPAPI store (secrets.rs) and the UI only sees its host. It's
//! fetched only while a link is set: when it's added, when the user presses
//! Refresh, and every 15 minutes while Murmur runs. Events are kept in memory.
//!
//! The ICS parser is our own, covering what Outlook emits: line folding,
//! escaped text, VTIMEZONE blocks with Windows zone names ("Eastern Standard
//! Time"), RRULE (daily/weekly/monthly/yearly with BYDAY, BYMONTHDAY,
//! BYMONTH, BYSETPOS, COUNT, UNTIL, INTERVAL, WKST), EXDATE, RECURRENCE-ID
//! overrides, cancelled events and all-day events. Zones are worked out from
//! the feed's own VTIMEZONE rules, so no time zone database is needed; a
//! zone the feed doesn't describe is read as this PC's local time.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::time::Duration as StdDuration;

use anyhow::{anyhow, bail, Result};
use chrono::{
    DateTime, Datelike, Days, Duration, Local, Months, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc, Weekday,
};
use parking_lot::Mutex;
use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::secrets;

/// Name of the link in the secrets store.
const SECRET: &str = "calendar";
/// How often the calendar is read again while Murmur runs.
const REFRESH_EVERY: StdDuration = StdDuration::from_secs(15 * 60);
/// A busy Outlook calendar with years of history is a few MB.
const MAX_FEED_BYTES: u64 = 30 * 1024 * 1024;
/// A meeting counts as "now" from this long before its start.
const EARLY: i64 = 10;
/// Events this long or longer (all-day blocks entered as times) are never used.
const MAX_EVENT_HOURS: i64 = 12;
/// Names offered for one meeting.
const MAX_NAMES: usize = 30;

/// One meeting on the calendar (one occurrence of a recurring one).
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub subject: String,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub all_day: bool,
    /// Shown as Free (TRANSP:TRANSPARENT): used only when nothing busy fits.
    pub free: bool,
    /// Display names of the organizer and attendees, "First Last".
    pub attendees: Vec<String>,
    /// The description with meeting-link boilerplate removed, on one line.
    pub description: String,
}

// ---------- Text format ----------

/// One content line: `NAME;PARAM=value:VALUE`.
#[derive(Debug, Clone)]
struct Prop {
    name: String,
    params: Vec<(String, String)>,
    value: String,
}

impl Prop {
    fn param(&self, name: &str) -> Option<&str> {
        self.params.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

#[derive(Debug, Default)]
struct Component {
    name: String,
    props: Vec<Prop>,
    children: Vec<Component>,
}

impl Component {
    fn prop(&self, name: &str) -> Option<&Prop> {
        self.props.iter().find(|p| p.name == name)
    }

    fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Prop> + 'a {
        self.props.iter().filter(move |p| p.name == name)
    }

    fn text(&self, name: &str) -> String {
        self.prop(name).map(|p| unescape(&p.value)).unwrap_or_default()
    }
}

/// Joins folded lines (a line break followed by a space or tab continues the
/// line). Works on bytes, since a fold can split a UTF-8 character.
fn unfold(raw: &[u8]) -> Vec<String> {
    let mut lines: Vec<Vec<u8>> = Vec::new();
    for line in raw.split(|&b| b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        match line.first() {
            Some(b' ' | b'\t') if !lines.is_empty() => lines.last_mut().unwrap().extend_from_slice(&line[1..]),
            _ => lines.push(line.to_vec()),
        }
    }
    lines.into_iter().map(|l| String::from_utf8_lossy(&l).into_owned()).filter(|l| !l.trim().is_empty()).collect()
}

/// Splits a content line at the first colon outside quotes.
fn parse_line(line: &str) -> Option<Prop> {
    let mut quoted = false;
    let mut colon = None;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ':' if !quoted => {
                colon = Some(i);
                break;
            }
            _ => {}
        }
    }
    let colon = colon?;
    let (head, value) = (&line[..colon], &line[colon + 1..]);
    let mut parts = Vec::new();
    let (mut start, mut quoted) = (0, false);
    for (i, c) in head.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ';' if !quoted => {
                parts.push(&head[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&head[start..]);
    let name = parts[0].trim().to_ascii_uppercase();
    let params = parts[1..]
        .iter()
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| (k.trim().to_ascii_uppercase(), v.trim().trim_matches('"').to_string()))
        .collect();
    Some(Prop { name, params, value: value.to_string() })
}

/// Undoes TEXT escaping: `\n`, `\,`, `\;`, `\\`.
fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n' | 'N') => out.push('\n'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

fn parse_components(raw: &[u8]) -> Vec<Component> {
    let mut stack: Vec<Component> = vec![Component::default()];
    for line in unfold(raw) {
        let Some(prop) = parse_line(&line) else { continue };
        match prop.name.as_str() {
            "BEGIN" => stack.push(Component { name: prop.value.trim().to_ascii_uppercase(), ..Default::default() }),
            "END" if stack.len() > 1 => {
                let done = stack.pop().unwrap();
                stack.last_mut().unwrap().children.push(done);
            }
            "END" => {}
            _ => stack.last_mut().unwrap().props.push(prop),
        }
    }
    // A feed cut off mid-way still gives what it has.
    while stack.len() > 1 {
        let done = stack.pop().unwrap();
        stack.last_mut().unwrap().children.push(done);
    }
    stack.pop().unwrap().children
}

// ---------- Times and zones ----------

/// A DATE or DATE-TIME value as written.
#[derive(Clone, Debug, PartialEq)]
enum When {
    Utc(NaiveDateTime),
    Zoned(NaiveDateTime, String),
    Floating(NaiveDateTime),
    Date(NaiveDate),
}

impl When {
    fn naive(&self) -> NaiveDateTime {
        match self {
            When::Utc(t) | When::Zoned(t, _) | When::Floating(t) => *t,
            When::Date(d) => d.and_time(NaiveTime::MIN),
        }
    }

    /// The same kind of value at another wall time (for recurrences).
    fn with(&self, t: NaiveDateTime) -> When {
        match self {
            When::Utc(_) => When::Utc(t),
            When::Zoned(_, z) => When::Zoned(t, z.clone()),
            When::Floating(_) => When::Floating(t),
            When::Date(_) => When::Date(t.date()),
        }
    }
}

fn parse_value(value: &str, tzid: Option<&str>, date_only: bool) -> Option<When> {
    let v = value.trim();
    if date_only || v.len() == 8 {
        return NaiveDate::parse_from_str(v, "%Y%m%d").ok().map(When::Date);
    }
    if let Some(utc) = v.strip_suffix('Z').or_else(|| v.strip_suffix('z')) {
        return NaiveDateTime::parse_from_str(utc, "%Y%m%dT%H%M%S").ok().map(When::Utc);
    }
    let t = NaiveDateTime::parse_from_str(v, "%Y%m%dT%H%M%S").ok()?;
    Some(match tzid {
        Some(z) if !z.is_empty() => When::Zoned(t, z.to_string()),
        _ => When::Floating(t),
    })
}

fn parse_when(prop: &Prop) -> Option<When> {
    let date_only = prop.param("VALUE").is_some_and(|v| v.eq_ignore_ascii_case("DATE"));
    parse_value(&prop.value, prop.param("TZID"), date_only)
}

/// EXDATE and RDATE may hold several values.
fn parse_list(prop: &Prop) -> Vec<When> {
    let date_only = prop.param("VALUE").is_some_and(|v| v.eq_ignore_ascii_case("DATE"));
    prop.value.split(',').filter_map(|v| parse_value(v, prop.param("TZID"), date_only)).collect()
}

/// One STANDARD or DAYLIGHT block of a VTIMEZONE.
#[derive(Debug)]
struct Observance {
    start: NaiveDateTime,
    offset_from: i64,
    offset_to: i64,
    rule: Option<Rule>,
    rdates: Vec<NaiveDateTime>,
}

#[derive(Debug, Default)]
struct Zone {
    observances: Vec<Observance>,
}

/// "-0500" → seconds.
fn parse_offset(s: &str) -> Option<i64> {
    let s = s.trim();
    let (sign, digits) = match s.as_bytes().first()? {
        b'-' => (-1, &s[1..]),
        b'+' => (1, &s[1..]),
        _ => (1, s),
    };
    if digits.len() < 4 || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let h: i64 = digits[0..2].parse().ok()?;
    let m: i64 = digits[2..4].parse().ok()?;
    let sec: i64 = if digits.len() >= 6 { digits[4..6].parse().ok()? } else { 0 };
    Some(sign * (h * 3600 + m * 60 + sec))
}

impl Zone {
    fn parse(c: &Component) -> Zone {
        let observances = c
            .children
            .iter()
            .filter(|o| o.name == "STANDARD" || o.name == "DAYLIGHT")
            .filter_map(|o| {
                let start = o.prop("DTSTART").and_then(parse_when)?.naive();
                let offset_to = parse_offset(&o.prop("TZOFFSETTO")?.value)?;
                let offset_from = o.prop("TZOFFSETFROM").and_then(|p| parse_offset(&p.value)).unwrap_or(offset_to);
                let rule = o.prop("RRULE").and_then(|p| Rule::parse(&p.value, None));
                let rdates = o.all("RDATE").flat_map(parse_list).map(|w| w.naive()).collect();
                Some(Observance { start, offset_from, offset_to, rule, rdates })
            })
            .collect();
        Zone { observances }
    }

    /// The UTC offset (seconds) at a wall time in this zone: the observance
    /// whose most recent onset is the latest one before `t`.
    fn offset_at(&self, t: NaiveDateTime) -> Option<i64> {
        let from = t - Duration::days(400);
        let mut best: Option<(NaiveDateTime, i64)> = None;
        for o in &self.observances {
            let mut onsets = o.rdates.clone();
            onsets.push(o.start);
            if let Some(rule) = &o.rule {
                let until = rule.until.as_ref().map(|u| u.naive() + Duration::seconds(o.offset_from));
                // Outlook's rules start in 1601; a plain yearly rule can start
                // two years back instead of walking four centuries each time.
                let base = if rule.freq == Freq::Yearly && rule.interval == 1 && rule.count.is_none() && o.start.year() < t.year() - 2 {
                    o.start.with_year(t.year() - 2).unwrap_or(o.start)
                } else {
                    o.start
                };
                onsets.extend(rule.expand(base, from, t, &|c| until.is_some_and(|u| c > u)));
            }
            for onset in onsets.into_iter().filter(|&s| s <= t) {
                if best.is_none_or(|(b, _)| onset > b) {
                    best = Some((onset, o.offset_to));
                }
            }
        }
        // Before the first onset, the earliest observance's "from" offset applies.
        best.map(|(_, off)| off).or_else(|| self.observances.iter().min_by_key(|o| o.start).map(|o| o.offset_from))
    }
}

/// Zone names that always mean UTC.
fn is_utc_name(tzid: &str) -> bool {
    let z = tzid.trim().trim_start_matches("tzone://Microsoft/").to_ascii_lowercase();
    matches!(z.as_str(), "utc" | "gmt" | "z" | "etc/utc" | "etc/gmt" | "coordinated universal time" | "(utc) coordinated universal time")
}

fn local_to_utc(t: NaiveDateTime) -> DateTime<Utc> {
    // A wall time skipped by the spring change is read an hour later.
    Local
        .from_local_datetime(&t)
        .earliest()
        .or_else(|| Local.from_local_datetime(&(t + Duration::hours(1))).earliest())
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(|| Utc.from_utc_datetime(&t))
}

fn to_utc(when: &When, zones: &HashMap<String, Zone>) -> DateTime<Utc> {
    match when {
        When::Utc(t) => Utc.from_utc_datetime(t),
        When::Zoned(t, z) if is_utc_name(z) => Utc.from_utc_datetime(t),
        When::Zoned(t, z) => match zones.get(z).and_then(|zone| zone.offset_at(*t)) {
            Some(offset) => Utc.from_utc_datetime(&(*t - Duration::seconds(offset))),
            None => local_to_utc(*t),
        },
        When::Floating(t) => local_to_utc(*t),
        // All-day events are days on the user's own calendar.
        When::Date(d) => local_to_utc(d.and_time(NaiveTime::MIN)),
    }
}

// ---------- Recurrence ----------

#[derive(Clone, Copy, Debug, PartialEq)]
enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

#[derive(Clone, Debug)]
struct Rule {
    freq: Freq,
    interval: u32,
    count: Option<u32>,
    until: Option<When>,
    /// (n, day): n = 0 every such day, 2 = the second, -1 = the last.
    by_day: Vec<(i32, Weekday)>,
    by_month_day: Vec<i32>,
    by_month: Vec<u32>,
    by_set_pos: Vec<i32>,
    week_start: Weekday,
}

fn weekday(code: &str) -> Option<Weekday> {
    Some(match code {
        "MO" => Weekday::Mon,
        "TU" => Weekday::Tue,
        "WE" => Weekday::Wed,
        "TH" => Weekday::Thu,
        "FR" => Weekday::Fri,
        "SA" => Weekday::Sat,
        "SU" => Weekday::Sun,
        _ => return None,
    })
}

/// Periods looked at before giving up (a daily rule for 100 years is 36,500).
const MAX_PERIODS: u32 = 50_000;
/// Candidate days looked at for one rule before giving up, so a hostile feed
/// can't keep the refresh busy.
const MAX_CANDIDATES: u32 = 200_000;
/// Largest INTERVAL followed; a rule with a bigger one is shown once.
const MAX_INTERVAL: u32 = 1000;
/// Longest BYDAY / BYMONTHDAY / BYMONTH / BYSETPOS list read.
const MAX_LIST: usize = 366;

impl Rule {
    /// Parses an RRULE value. Rules Murmur can't follow (hourly, minutely)
    /// return None, and the event is then shown once.
    fn parse(value: &str, tzid: Option<&str>) -> Option<Rule> {
        let mut rule = Rule {
            freq: Freq::Daily,
            interval: 1,
            count: None,
            until: None,
            by_day: Vec::new(),
            by_month_day: Vec::new(),
            by_month: Vec::new(),
            by_set_pos: Vec::new(),
            week_start: Weekday::Mon,
        };
        let mut freq = None;
        for part in value.split(';') {
            let Some((k, v)) = part.split_once('=') else { continue };
            let v = v.trim().to_ascii_uppercase();
            let nums = |range: std::ops::RangeInclusive<i32>| {
                let mut list: Vec<i32> = v
                    .split(',')
                    .take(MAX_LIST)
                    .filter_map(|n| n.trim().parse::<i32>().ok())
                    .filter(|n| *n != 0 && range.contains(n))
                    .collect();
                list.sort();
                list.dedup();
                list
            };
            match k.trim().to_ascii_uppercase().as_str() {
                "FREQ" => {
                    freq = Some(match v.as_str() {
                        "DAILY" => Freq::Daily,
                        "WEEKLY" => Freq::Weekly,
                        "MONTHLY" => Freq::Monthly,
                        "YEARLY" => Freq::Yearly,
                        _ => return None,
                    })
                }
                "INTERVAL" => {
                    rule.interval = match v.parse::<u64>() {
                        Ok(n) if n > MAX_INTERVAL as u64 => return None,
                        Ok(n) => (n as u32).max(1),
                        // Digits too long for a u64 are a huge interval too.
                        Err(_) if !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()) => return None,
                        Err(_) => 1,
                    }
                }
                "COUNT" => rule.count = v.parse().ok(),
                "UNTIL" => rule.until = parse_value(&v, tzid, false),
                "BYDAY" => {
                    rule.by_day = v
                        .split(',')
                        .take(MAX_LIST)
                        .filter_map(|d| {
                            let d = d.trim();
                            // The day code is the last two bytes; a split inside
                            // a multibyte character means it isn't a day code.
                            let cut = d.len().checked_sub(2).filter(|&i| d.is_char_boundary(i))?;
                            let (n, code) = d.split_at(cut);
                            let n: i32 = if n.is_empty() || n == "+" { 0 } else { n.trim_start_matches('+').parse().ok()? };
                            if !(-53..=53).contains(&n) {
                                return None;
                            }
                            Some((n, weekday(code)?))
                        })
                        .collect();
                    rule.by_day.sort_by_key(|&(n, wd)| (n, wd.num_days_from_monday()));
                    rule.by_day.dedup();
                }
                "BYMONTHDAY" => rule.by_month_day = nums(-31..=31),
                "BYMONTH" => rule.by_month = nums(1..=12).into_iter().map(|m| m as u32).collect(),
                "BYSETPOS" => rule.by_set_pos = nums(-366..=366),
                "WKST" => rule.week_start = weekday(&v).unwrap_or(Weekday::Mon),
                _ => {}
            }
        }
        rule.freq = freq?;
        Some(rule)
    }

    /// BYMONTHDAY for a single day (daily rules): 31 or -1 for the last day.
    fn month_day_matches(&self, day: NaiveDate) -> bool {
        let Some(last) = day.with_day(1).and_then(|d| d.checked_add_months(Months::new(1))).and_then(|d| d.pred_opt()) else {
            return false;
        };
        let len = last.day() as i32;
        let d = day.day() as i32;
        self.by_month_day.iter().any(|&m| m == d || m < 0 && len + m + 1 == d)
    }

    /// Days of one month that match BYMONTHDAY / BYDAY (or `default_day`).
    fn days_in_month(&self, year: i32, month: u32, default_day: u32) -> Vec<NaiveDate> {
        let Some(first) = NaiveDate::from_ymd_opt(year, month, 1) else { return Vec::new() };
        let Some(last) = first.checked_add_months(Months::new(1)).and_then(|d| d.pred_opt()) else { return Vec::new() };
        let len = last.day() as i32;
        let by_month_day: Vec<NaiveDate> = self
            .by_month_day
            .iter()
            .filter_map(|&d| {
                let d = if d < 0 { len + d + 1 } else { d };
                (1..=len).contains(&d).then(|| first.with_day(d as u32)).flatten()
            })
            .collect();
        let mut by_day: Vec<NaiveDate> = Vec::new();
        let mut of_weekday: [Vec<NaiveDate>; 7] = Default::default();
        for d in first.iter_days().take_while(|d| d.month() == month) {
            of_weekday[d.weekday().num_days_from_monday() as usize].push(d);
        }
        for &(n, wd) in &self.by_day {
            let all = &of_weekday[wd.num_days_from_monday() as usize];
            match n {
                0 => by_day.extend(all.iter().copied()),
                n if n > 0 => by_day.extend(all.get(n as usize - 1)),
                n => by_day.extend(all.len().checked_sub(n.unsigned_abs() as usize).and_then(|i| all.get(i))),
            }
        }
        let mut days = match (self.by_month_day.is_empty(), self.by_day.is_empty()) {
            (true, true) => first.with_day(default_day).into_iter().collect(),
            (false, true) => by_month_day,
            (true, false) => by_day,
            (false, false) => by_month_day.into_iter().filter(|d| by_day.contains(d)).collect(),
        };
        days.sort();
        days.dedup();
        days
    }

    /// The candidate days of the `k`th period after `start`, before
    /// BYSETPOS. Also returns the first day of the period. None once the
    /// period is past the dates chrono can represent.
    fn period(&self, start: NaiveDate, k: u32) -> Option<(NaiveDate, Vec<NaiveDate>)> {
        let step = k.checked_mul(self.interval)?;
        let month_ok = |d: &NaiveDate| self.by_month.is_empty() || self.by_month.contains(&d.month());
        match self.freq {
            Freq::Daily => {
                let day = start.checked_add_days(Days::new(step as u64))?;
                let ok = month_ok(&day)
                    && (self.by_day.is_empty() || self.by_day.iter().any(|&(_, wd)| wd == day.weekday()))
                    && (self.by_month_day.is_empty() || self.month_day_matches(day));
                Some((day, if ok { vec![day] } else { Vec::new() }))
            }
            Freq::Weekly => {
                let back = (7 + start.weekday().num_days_from_monday() as u64 - self.week_start.num_days_from_monday() as u64) % 7;
                let week = start.checked_sub_days(Days::new(back))?.checked_add_days(Days::new(step as u64 * 7))?;
                let days: Vec<Weekday> = if self.by_day.is_empty() { vec![start.weekday()] } else { self.by_day.iter().map(|&(_, wd)| wd).collect() };
                let mut out: Vec<NaiveDate> = (0..7)
                    .filter_map(|i| week.checked_add_days(Days::new(i)))
                    .filter(|d| days.contains(&d.weekday()) && month_ok(d))
                    .collect();
                out.sort();
                Some((week, out))
            }
            Freq::Monthly => {
                let first = start.with_day(1)?.checked_add_months(Months::new(step))?;
                let out = if month_ok(&first) { self.days_in_month(first.year(), first.month(), start.day()) } else { Vec::new() };
                Some((first, out))
            }
            Freq::Yearly => {
                let year = start.year().checked_add(i32::try_from(step).ok()?)?;
                let first = NaiveDate::from_ymd_opt(year, 1, 1)?;
                let months = if self.by_month.is_empty() { vec![start.month()] } else { self.by_month.clone() };
                let mut out = Vec::new();
                for m in months {
                    if self.by_month_day.is_empty() && self.by_day.is_empty() {
                        out.extend(NaiveDate::from_ymd_opt(year, m, start.day()));
                    } else {
                        out.extend(self.days_in_month(year, m, start.day()));
                    }
                }
                out.sort();
                Some((first, out))
            }
        }
    }

    /// Wall times of the occurrences between `from` and `to` (inclusive),
    /// counting from `start`. `past_until` says whether a time is after UNTIL.
    fn expand(
        &self,
        start: NaiveDateTime,
        from: NaiveDateTime,
        to: NaiveDateTime,
        past_until: &dyn Fn(NaiveDateTime) -> bool,
    ) -> Vec<NaiveDateTime> {
        let mut out = Vec::new();
        let mut seen = 0u32;
        let mut looked = 0u32;
        for k in 0..MAX_PERIODS {
            // Past the last date chrono can represent: stop expanding.
            let Some((period_start, mut days)) = self.period(start.date(), k) else { break };
            if period_start > to.date() {
                break;
            }
            looked = looked.saturating_add(days.len() as u32 + 1);
            if looked > MAX_CANDIDATES {
                break;
            }
            if !self.by_set_pos.is_empty() {
                let len = days.len() as i32;
                let mut picked: Vec<NaiveDate> = self
                    .by_set_pos
                    .iter()
                    .filter_map(|&p| {
                        let i = if p > 0 { p - 1 } else { len + p };
                        (0..len).contains(&i).then(|| days[i as usize])
                    })
                    .collect();
                picked.sort();
                picked.dedup();
                days = picked;
            }
            for day in days {
                let t = day.and_time(start.time());
                if t < start {
                    continue;
                }
                if past_until(t) || t > to {
                    return out;
                }
                seen += 1;
                if t >= from {
                    out.push(t);
                }
                if self.count.is_some_and(|c| seen >= c) {
                    return out;
                }
            }
        }
        out
    }
}

// ---------- Events ----------

/// "Organizer, Lead" → "Lead Organizer"; leaves "Guest Speaker, Ph.D." alone.
fn display_name(cn: &str) -> Option<String> {
    let name = cn.trim().trim_matches(['"', '\'']).trim();
    if name.is_empty() || name.contains('@') {
        return None;
    }
    if let Some((last, first)) = name.split_once(", ") {
        let words = |s: &str| s.split_whitespace().count();
        if !first.contains([',', '.']) && (1..=2).contains(&words(last)) && (1..=2).contains(&words(first)) {
            return Some(format!("{} {}", first.trim(), last.trim()));
        }
    }
    Some(name.to_string())
}

fn attendees(c: &Component) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for p in c.all("ORGANIZER").chain(c.all("ATTENDEE")) {
        // Rooms and equipment aren't people.
        if p.param("CUTYPE").is_some_and(|t| matches!(t.to_ascii_uppercase().as_str(), "ROOM" | "RESOURCE")) {
            continue;
        }
        if let Some(name) = p.param("CN").and_then(display_name) {
            if !names.iter().any(|n| n.eq_ignore_ascii_case(&name)) && names.len() < MAX_NAMES {
                names.push(name);
            }
        }
    }
    names
}

/// Where Teams, Zoom and Meet invitations start their joining instructions.
const BOILERPLATE: &[&str] = &[
    "________",
    "-::~:~::",
    "microsoft teams meeting",
    "microsoft teams need help",
    "join on your computer",
    "join the meeting now",
    "click here to join",
    "join zoom meeting",
    "join with google meet",
    "meeting id:",
    "passcode:",
];

/// The part of a description worth giving whisper: no joining
/// instructions, links or email addresses, on one line.
fn clean_description(text: &str) -> String {
    let lower = text.to_lowercase();
    // Cut at the first marker (byte offsets of `lower` only match `text` for ASCII; see lesson 7).
    let cut = BOILERPLATE
        .iter()
        .filter_map(|m| lower.find(m))
        .min()
        .filter(|_| lower.len() == text.len())
        .unwrap_or(text.len());
    let kept = text.get(..cut).unwrap_or(text);
    kept.split_whitespace()
        .filter(|w| {
            let w = w.trim_matches(['<', '>', '(', ')', '[', ']']).to_ascii_lowercase();
            !(w.starts_with("http") || w.starts_with("www.") || w.starts_with("mailto:") || w.contains('@'))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_cancelled(c: &Component) -> bool {
    let status = c.text("STATUS");
    let subject = c.text("SUMMARY").trim_start().to_ascii_lowercase();
    status.eq_ignore_ascii_case("CANCELLED") || subject.starts_with("canceled:") || subject.starts_with("cancelled:")
}

fn is_free(c: &Component) -> bool {
    c.text("TRANSP").eq_ignore_ascii_case("TRANSPARENT")
        || c.text("X-MICROSOFT-CDO-BUSYSTATUS").eq_ignore_ascii_case("FREE")
}

/// "PT1H30M", "P1D", "P1W" → a duration.
fn parse_duration(s: &str) -> Option<Duration> {
    let s = s.trim();
    let (sign, s) = match s.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, s.trim_start_matches('+')),
    };
    let s = s.strip_prefix('P')?;
    let mut total = 0i64;
    let mut num = String::new();
    for c in s.chars() {
        match c {
            '0'..='9' => num.push(c),
            'T' => {}
            _ => {
                let n: i64 = num.parse().ok()?;
                num.clear();
                total += n * match c {
                    'W' => 604_800,
                    'D' => 86_400,
                    'H' => 3_600,
                    'M' => 60,
                    'S' => 1,
                    _ => return None,
                };
            }
        }
    }
    Some(Duration::seconds(sign * total))
}

/// Every event occurrence overlapping `from`..`to`, sorted by start.
/// Cancelled events and cancelled occurrences are left out.
pub fn parse(raw: &[u8], from: DateTime<Utc>, to: DateTime<Utc>) -> Result<Vec<Event>> {
    let top = parse_components(raw);
    let Some(cal) = top.iter().find(|c| c.name == "VCALENDAR") else {
        bail!("That link didn't return a calendar. Use the ICS link, not the HTML one");
    };
    let zones: HashMap<String, Zone> = cal
        .children
        .iter()
        .filter(|c| c.name == "VTIMEZONE")
        .filter_map(|c| Some((c.prop("TZID")?.value.trim().to_string(), Zone::parse(c))))
        .collect();
    let vevents: Vec<&Component> = cal.children.iter().filter(|c| c.name == "VEVENT").collect();

    // Occurrences replaced by an override (moved, edited or cancelled), per UID.
    let mut overridden: HashMap<String, HashSet<DateTime<Utc>>> = HashMap::new();
    for e in &vevents {
        if let Some(rid) = e.prop("RECURRENCE-ID").and_then(parse_when) {
            overridden.entry(e.text("UID")).or_default().insert(to_utc(&rid, &zones));
        }
    }

    let mut out = Vec::new();
    for e in vevents {
        if is_cancelled(e) {
            continue;
        }
        let Some(start) = e.prop("DTSTART").and_then(parse_when) else { continue };
        let all_day = matches!(start, When::Date(_));
        let start_utc = to_utc(&start, &zones);
        let length = match (e.prop("DTEND").and_then(parse_when), e.prop("DURATION")) {
            (Some(end), _) => to_utc(&end, &zones) - start_utc,
            (None, Some(d)) => parse_duration(&d.value).unwrap_or_default(),
            (None, None) if all_day => Duration::days(1),
            (None, None) => Duration::zero(),
        };
        let length = length.max(Duration::zero());
        let make = |begin: DateTime<Utc>| Event {
            subject: e.text("SUMMARY").trim().to_string(),
            start: begin,
            end: begin + length,
            all_day,
            free: is_free(e),
            attendees: attendees(e),
            description: clean_description(&e.text("DESCRIPTION")),
        };
        let overlaps = |begin: DateTime<Utc>| begin < to && begin + length > from;

        let rule = e
            .prop("RRULE")
            .filter(|_| e.prop("RECURRENCE-ID").is_none())
            .and_then(|p| Rule::parse(&p.value, start_tzid(&start)));
        let Some(rule) = rule else {
            if overlaps(start_utc) {
                out.push(make(start_utc));
            }
            continue;
        };
        let skip: HashSet<DateTime<Utc>> = e
            .all("EXDATE")
            .flat_map(parse_list)
            .map(|w| to_utc(&w, &zones))
            .chain(overridden.get(&e.text("UID")).into_iter().flatten().copied())
            .collect();
        let until = rule.until.as_ref().map(|u| to_utc(u, &zones));
        // The window in wall time, widened by a day each way for zone offsets and the event's length.
        let wall_from = from.naive_utc() - length - Duration::days(1);
        let wall_to = to.naive_utc() + Duration::days(1);
        let past_until = |t: NaiveDateTime| until.is_some_and(|u| to_utc(&start.with(t), &zones) > u);
        let mut extra: Vec<When> = e.all("RDATE").flat_map(parse_list).collect();
        extra.extend(rule.expand(start.naive(), wall_from, wall_to, &past_until).into_iter().map(|t| start.with(t)));
        for w in extra {
            let begin = to_utc(&w, &zones);
            if overlaps(begin) && !skip.contains(&begin) {
                out.push(make(begin));
            }
        }
    }
    out.sort_by_key(|e| (e.start, e.end));
    out.dedup_by(|a, b| a.start == b.start && a.subject == b.subject);
    Ok(out)
}

fn start_tzid(w: &When) -> Option<&str> {
    match w {
        When::Zoned(_, z) => Some(z),
        _ => None,
    }
}

/// What a calendar published with "Availability only" calls every event.
fn availability_only(subject: &str) -> bool {
    ["busy", "tentative", "free", "away", "out of office", "working elsewhere"].contains(&subject.trim().to_lowercase().as_str())
}

/// Timed meetings with a real subject, the kind that can be "now".
fn usable(e: &Event) -> bool {
    !e.all_day && e.end - e.start < Duration::hours(MAX_EVENT_HOURS) && !e.subject.is_empty() && !availability_only(&e.subject)
}

/// The meeting a recording starting at `now` is most likely for: one that's
/// on now or starts within 10 minutes, overlapping the next half hour the
/// most (so at 2:58 the 3:00 meeting wins over the 2:00 one running late).
/// Busy meetings win over ones shown as Free; ties go to the later start.
pub fn pick(events: &[Event], now: DateTime<Utc>) -> Option<&Event> {
    let window_end = now + Duration::minutes(30);
    events
        .iter()
        .filter(|e| usable(e) && e.start <= now + Duration::minutes(EARLY) && e.end > now + Duration::minutes(1))
        .max_by_key(|e| {
            let overlap = (e.end.min(window_end) - e.start.max(now)).num_seconds();
            (!e.free, overlap, e.start)
        })
}

/// Meetings in this week (Monday to Sunday, local time).
fn this_week(events: &[Event], now: DateTime<Local>) -> usize {
    let monday = now.date_naive() - Duration::days(now.weekday().num_days_from_monday() as i64);
    let from = local_to_utc(monday.and_time(NaiveTime::MIN));
    let to = from + Duration::days(7);
    events.iter().filter(|e| usable(e) && e.start >= from && e.start < to).count()
}

// ---------- Whisper hint ----------

/// What the meeting is about, for whisper's prompt, at most `max` characters:
/// the topic the user typed first, then the calendar's subject (unless the
/// topic already says it), attendee names, and as much of the description as
/// fits. Empty when there's neither.
pub fn about(topic: &str, event: Option<&Event>, max: usize) -> String {
    let topic: String = topic.trim().chars().take(max).collect();
    let topic = topic.trim_end_matches(['.', ' ']);
    let mut out = if topic.is_empty() { String::new() } else { format!("A meeting about {topic}.") };
    let Some(event) = event else { return out };
    let len = |s: &str| s.chars().count();
    let fits = |out: &String, piece: &str| len(out) + usize::from(!out.is_empty()) + len(piece) <= max;
    let push = |out: &mut String, piece: &str| {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(piece);
    };

    let subject = event.subject.trim().trim_end_matches(['.', ' ']);
    if !subject.is_empty() && !topic.to_lowercase().contains(&subject.to_lowercase()) {
        let piece = if topic.is_empty() { format!("A meeting about {subject}.") } else { format!("{subject}.") };
        if fits(&out, &piece) {
            push(&mut out, &piece);
        }
    }

    let mut names: Vec<&str> = Vec::new();
    for name in &event.attendees {
        let mut trial = names.clone();
        trial.push(name);
        if fits(&out, &format!("With {}.", trial.join(", "))) {
            names = trial;
        }
    }
    if !names.is_empty() {
        push(&mut out, &format!("With {}.", names.join(", ")));
    }

    let room = max.saturating_sub(len(&out) + usize::from(!out.is_empty()));
    if room >= 24 && !event.description.is_empty() {
        let mut slice = String::new();
        for word in event.description.split_whitespace() {
            if len(&slice) + usize::from(!slice.is_empty()) + len(word) > room {
                break;
            }
            if !slice.is_empty() {
                slice.push(' ');
            }
            slice.push_str(word);
        }
        if len(&slice) >= 12 {
            push(&mut out, &slice);
        }
    }
    out
}

// ---------- Link, cache and refresh ----------

/// What the UI is told about one meeting.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventView {
    pub subject: String,
    pub start: String,
    pub end: String,
}

impl From<&Event> for EventView {
    fn from(e: &Event) -> Self {
        Self { subject: e.subject.clone(), start: e.start.to_rfc3339(), end: e.end.to_rfc3339() }
    }
}

/// Settings → Meetings → Calendar, and the "Now: …" line on the Meetings page.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarStatus {
    /// A link is saved.
    pub linked: bool,
    /// The link's host, e.g. "outlook.office365.com/…k3Qw"; never the link.
    pub hint: Option<String>,
    /// "off", "loading", "ok" or "error".
    pub state: &'static str,
    /// "Connected · 12 meetings this week", or what went wrong.
    pub message: Option<String>,
    pub synced_at: Option<String>,
    /// The meeting a recording started now would use.
    pub now: Option<EventView>,
    /// The next meeting starting later, within 12 hours.
    pub next: Option<EventView>,
}

#[derive(Default)]
struct State {
    events: Vec<Event>,
    synced: Option<DateTime<Utc>>,
    error: Option<String>,
    loading: bool,
    /// The meeting being recorded and the calendar event it was matched to.
    live: Option<(i64, Event)>,
}

static STATE: Mutex<State> = Mutex::new(State {
    events: Vec::new(),
    synced: None,
    error: None,
    loading: false,
    live: None,
});

/// Outlook gives an HTML link and an ICS link; the HTML one ends in
/// calendar.html and the ICS one is the same with .ics. webcal:// is https.
pub fn normalize_link(link: &str) -> Result<String> {
    let link = link.trim();
    if link.is_empty() {
        bail!("Paste the calendar's ICS link");
    }
    if link.len() > 2048 || link.chars().any(|c| c.is_whitespace() || c.is_control()) {
        bail!("That doesn't look like a calendar link");
    }
    let lower = link.to_ascii_lowercase();
    let link = if lower.starts_with("webcal://") {
        format!("https://{}", &link["webcal://".len()..])
    } else if lower.starts_with("https://") {
        link.to_string()
    } else if lower.starts_with("http://") {
        bail!("The link should start with https://");
    } else {
        bail!("That doesn't look like a calendar link. In Outlook, copy the ICS link");
    };
    Ok(match link.strip_suffix("/calendar.html") {
        Some(base) => format!("{base}/calendar.ics"),
        None => link,
    })
}

/// "outlook.office365.com/…k3Qw": enough to recognise the link, not to use it.
pub fn mask(link: &str) -> String {
    let rest = link.split_once("://").map(|(_, r)| r).unwrap_or(link);
    let host = rest.split('/').next().unwrap_or("");
    // The secret part is the longest path segment.
    let token = rest.split('/').skip(1).max_by_key(|s| s.len()).unwrap_or("");
    let tail: String = token.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
    if tail.is_empty() { format!("{host}/…") } else { format!("{host}/…{tail}") }
}

/// Downloads the feed. Errors never contain the link.
fn download(link: &str) -> Result<Vec<u8>> {
    let client = reqwest::blocking::Client::builder()
        .timeout(StdDuration::from_secs(30))
        .user_agent(concat!("Murmur/", env!("CARGO_PKG_VERSION")))
        // Follow redirects only to other https addresses.
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.url().scheme() == "https" && attempt.previous().len() < 5 {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .build()?;
    let response = client.get(link).send().map_err(|e| anyhow!("Couldn't reach the calendar: {}", e.without_url()))?;
    let status = response.status();
    if status.as_u16() == 404 || status.as_u16() == 401 || status.as_u16() == 403 {
        bail!(
            "Outlook didn't accept the link (HTTP {}). It may have been unpublished or replaced: publish the calendar again and paste the new ICS link",
            status.as_u16()
        );
    }
    if !status.is_success() {
        bail!("The calendar server answered HTTP {}. Try again later", status.as_u16());
    }
    let mut body = Vec::new();
    response
        .take(MAX_FEED_BYTES + 1)
        .read_to_end(&mut body)
        .map_err(|e| anyhow!("Couldn't read the calendar: {e}"))?;
    if body.len() as u64 > MAX_FEED_BYTES {
        bail!("The calendar is too big to read (over 30 MB)");
    }
    Ok(body)
}

/// Reads the calendar from two weeks back to four weeks ahead. A panic
/// while reading (a feed the parser trips over) becomes an error, so the
/// refresh always finishes and `loading` is always reset.
fn fetch(link: &str) -> Result<Vec<Event>> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let body = download(link)?;
        let now = Utc::now();
        parse(&body, now - Duration::days(14), now + Duration::days(28))
    }))
    .unwrap_or_else(|_| Err(anyhow!("Couldn't read the calendar: it has something Murmur can't follow")))
}

pub fn status() -> CalendarStatus {
    let link = secrets::get(SECRET);
    let s = STATE.lock();
    let now = Utc::now();
    let current = pick(&s.events, now);
    let next = s
        .events
        .iter()
        .filter(|e| usable(e) && e.start > now && e.start < now + Duration::hours(12) && Some(*e) != current)
        .min_by_key(|e| e.start);
    let state = match (&link, s.loading, &s.error, s.synced) {
        (None, ..) => "off",
        (_, true, ..) => "loading",
        (_, _, Some(_), _) => "error",
        (_, _, _, Some(_)) => "ok",
        _ => "loading",
    };
    let message = match state {
        "error" => s.error.clone(),
        "ok" if !s.events.is_empty() && s.events.iter().all(|e| availability_only(&e.subject)) => Some(
            "Connected, but the calendar only shares when you're busy. Publish it again with \"Can view all details\"".into(),
        ),
        "ok" => {
            let n = this_week(&s.events, Local::now());
            Some(format!("Connected · {n} meeting{} this week", if n == 1 { "" } else { "s" }))
        }
        _ => None,
    };
    CalendarStatus {
        linked: link.is_some(),
        hint: link.as_deref().map(mask),
        state,
        message,
        synced_at: s.synced.map(|t| t.to_rfc3339()),
        now: if link.is_some() { current.map(EventView::from) } else { None },
        next: if link.is_some() { next.map(EventView::from) } else { None },
    }
}

/// Reads the calendar again now (when a link is set) and tells the UI.
pub fn refresh(app: &AppHandle) -> CalendarStatus {
    let Some(link) = secrets::get(SECRET) else {
        return status();
    };
    STATE.lock().loading = true;
    let _ = app.emit("calendar", status());
    let result = fetch(&link);
    {
        let mut s = STATE.lock();
        s.loading = false;
        match result {
            Ok(events) => {
                s.events = events;
                s.synced = Some(Utc::now());
                s.error = None;
            }
            // Keep the last good copy; a short outage shouldn't lose the meeting.
            Err(e) => s.error = Some(e.to_string()),
        }
    }
    let now = status();
    let _ = app.emit("calendar", now.clone());
    now
}

/// Saves a new link after checking it works; an empty link removes it.
pub fn set_link(app: &AppHandle, link: &str) -> Result<CalendarStatus> {
    if link.trim().is_empty() {
        secrets::set(SECRET, "")?;
        let mut s = STATE.lock();
        let live = s.live.take();
        *s = State { live, ..Default::default() };
        drop(s);
        let now = status();
        let _ = app.emit("calendar", now.clone());
        return Ok(now);
    }
    let link = normalize_link(link)?;
    let events = fetch(&link)?;
    secrets::set(SECRET, &link)?;
    {
        let mut s = STATE.lock();
        s.events = events;
        s.synced = Some(Utc::now());
        s.error = None;
    }
    let now = status();
    let _ = app.emit("calendar", now.clone());
    Ok(now)
}

/// Keeps the calendar fresh: shortly after startup, then every 15 minutes,
/// only while a link is set.
pub fn start(app: AppHandle) {
    std::thread::Builder::new()
        .name("calendar".into())
        .spawn(move || {
            std::thread::sleep(StdDuration::from_secs(5));
            loop {
                let due = {
                    let s = STATE.lock();
                    !s.loading && s.synced.is_none_or(|t| (Utc::now() - t).to_std().unwrap_or_default() >= REFRESH_EVERY)
                };
                // After a failure, try again at the usual pace rather than every minute.
                let failed_recently = STATE.lock().error.is_some();
                if due && secrets::get(SECRET).is_some() {
                    // A panic here must not end the refresh thread for the session.
                    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| refresh(&app))).is_err() {
                        let mut s = STATE.lock();
                        s.loading = false;
                        s.error = Some("Couldn't read the calendar".into());
                    }
                    if failed_recently {
                        std::thread::sleep(REFRESH_EVERY);
                    }
                }
                std::thread::sleep(StdDuration::from_secs(60));
            }
        })
        .ok();
}

/// The meeting happening now, if a calendar is linked.
pub fn event_now() -> Option<Event> {
    secrets::get(SECRET)?;
    let s = STATE.lock();
    pick(&s.events, Utc::now()).cloned()
}

/// Remembers which event a meeting was started for, for its whisper hint.
pub fn set_live(meeting_id: i64, event: Option<Event>) {
    STATE.lock().live = event.map(|e| (meeting_id, e));
}

/// The event meeting `meeting_id` was started for.
pub fn live(meeting_id: i64) -> Option<Event> {
    STATE.lock().live.as_ref().filter(|(id, _)| *id == meeting_id).map(|(_, e)| e.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Outlook's Eastern time zone block, as Outlook on the web publishes it.
    const EASTERN: &str = "BEGIN:VTIMEZONE\r
TZID:Eastern Standard Time\r
BEGIN:STANDARD\r
DTSTART:16010101T020000\r
TZOFFSETFROM:-0400\r
TZOFFSETTO:-0500\r
RRULE:FREQ=YEARLY;INTERVAL=1;BYDAY=1SU;BYMONTH=11\r
END:STANDARD\r
BEGIN:DAYLIGHT\r
DTSTART:16010101T020000\r
TZOFFSETFROM:-0500\r
TZOFFSETTO:-0400\r
RRULE:FREQ=YEARLY;INTERVAL=1;BYDAY=2SU;BYMONTH=3\r
END:DAYLIGHT\r
END:VTIMEZONE\r
";

    fn calendar(events: &str) -> Vec<u8> {
        format!(
            "BEGIN:VCALENDAR\r\nMETHOD:PUBLISH\r\nPRODID:Microsoft Exchange Server 2010\r\nVERSION:2.0\r\nX-WR-CALNAME:Calendar\r\n{EASTERN}{events}END:VCALENDAR\r\n"
        )
        .into_bytes()
    }

    fn utc(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn window() -> (DateTime<Utc>, DateTime<Utc>) {
        (utc("2026-10-01T00:00:00Z"), utc("2026-12-01T00:00:00Z"))
    }

    /// A weekly Tuesday sync at 3 pm Eastern, with one week moved to
    /// Wednesday and retitled, one week cancelled through an override, and
    /// one week deleted (EXDATE). The feed is folded at 75 bytes the way
    /// Exchange does it, and has Teams boilerplate in the description.
    const WEEKLY: &str = "BEGIN:VEVENT\r
DESCRIPTION:Review the schedule and the budget\\, then plan the week.\\n\\n_\r
 _______________________________________________________________________________\r
 \\nMicrosoft Teams meeting\\nJoin on your computer\\, mobile app or room device\\n\r
 Click here to join the meeting<https://teams.microsoft.com/l/meetup-join/19%3a>\\n\r
UID:040000008200E00074C5B7101A82E00800000000A1B2C3\r
RRULE:FREQ=WEEKLY;UNTIL=20261201T200000Z;INTERVAL=1;BYDAY=TU;WKST=SU\r
EXDATE;TZID=Eastern Standard Time:20261117T150000\r
SUMMARY:Weekly sync\r
DTSTART;TZID=Eastern Standard Time:20261006T150000\r
DTEND;TZID=Eastern Standard Time:20261006T153000\r
CLASS:PUBLIC\r
PRIORITY:5\r
TRANSP:OPAQUE\r
STATUS:CONFIRMED\r
SEQUENCE:3\r
LOCATION:Microsoft Teams Meeting\r
ORGANIZER;CN=\"Organizer, Lead\":mailto:organizer@example.com\r
ATTENDEE;ROLE=REQ-PARTICIPANT;PARTSTAT=ACCEPTED;RSVP=TRUE;CN=Attendee One:mailto:\r
 attendee1@example.com\r
ATTENDEE;ROLE=OPT-PARTICIPANT;CN=Guest Speaker, Ph.D.:mailto:guest@example.com\r
ATTENDEE;CUTYPE=ROOM;CN=Room 4B:mailto:room4b@example.com\r
X-MICROSOFT-CDO-BUSYSTATUS:BUSY\r
END:VEVENT\r
BEGIN:VEVENT\r
UID:040000008200E00074C5B7101A82E00800000000A1B2C3\r
RECURRENCE-ID;TZID=Eastern Standard Time:20261020T150000\r
SUMMARY:Weekly sync (moved)\r
DTSTART;TZID=Eastern Standard Time:20261021T160000\r
DTEND;TZID=Eastern Standard Time:20261021T163000\r
STATUS:CONFIRMED\r
END:VEVENT\r
BEGIN:VEVENT\r
UID:040000008200E00074C5B7101A82E00800000000A1B2C3\r
RECURRENCE-ID;TZID=Eastern Standard Time:20261027T150000\r
SUMMARY:Canceled: Weekly sync\r
DTSTART;TZID=Eastern Standard Time:20261027T150000\r
DTEND;TZID=Eastern Standard Time:20261027T153000\r
STATUS:CANCELLED\r
END:VEVENT\r
";

    #[test]
    fn weekly_meeting_with_exceptions() {
        let (from, to) = window();
        let events = parse(&calendar(WEEKLY), from, to).unwrap();
        let starts: Vec<(String, String)> =
            events.iter().map(|e| (e.start.to_rfc3339(), e.subject.clone())).collect();
        let expected = [
            // 3 pm EDT = 19:00 UTC
            ("2026-10-06T19:00:00+00:00", "Weekly sync"),
            ("2026-10-13T19:00:00+00:00", "Weekly sync"),
            // moved to Wednesday 4 pm
            ("2026-10-21T20:00:00+00:00", "Weekly sync (moved)"),
            // the 27th was cancelled; Nov 1 the clocks go back: 3 pm EST = 20:00 UTC
            ("2026-11-03T20:00:00+00:00", "Weekly sync"),
            ("2026-11-10T20:00:00+00:00", "Weekly sync"),
            // the 17th was deleted
            ("2026-11-24T20:00:00+00:00", "Weekly sync"),
        ];
        let expected: Vec<(String, String)> = expected.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        assert_eq!(starts, expected);
        let first = &events[0];
        assert_eq!(first.end - first.start, Duration::minutes(30));
        assert_eq!(first.attendees, ["Lead Organizer", "Attendee One", "Guest Speaker, Ph.D."]);
        assert_eq!(first.description, "Review the schedule and the budget, then plan the week.");
        assert!(!first.all_day && !first.free);
    }

    #[test]
    fn until_and_count_stop_a_series() {
        let (from, to) = window();
        let ics = calendar(
            "BEGIN:VEVENT\r\nUID:a\r\nSUMMARY:Standup\r\nRRULE:FREQ=DAILY;COUNT=3\r\n\
             DTSTART;TZID=Eastern Standard Time:20261008T093000\r\nDTEND;TZID=Eastern Standard Time:20261008T094500\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:b\r\nSUMMARY:Weekdays\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR;UNTIL=20261013T130000Z\r\n\
             DTSTART;TZID=Eastern Standard Time:20261009T090000\r\nDTEND;TZID=Eastern Standard Time:20261009T091500\r\nEND:VEVENT\r\n",
        );
        let events = parse(&ics, from, to).unwrap();
        let of = |s: &str| events.iter().filter(|e| e.subject == s).map(|e| e.start.to_rfc3339()).collect::<Vec<_>>();
        assert_eq!(of("Standup"), ["2026-10-08T13:30:00+00:00", "2026-10-09T13:30:00+00:00", "2026-10-10T13:30:00+00:00"]);
        // Fri 9th, Mon 12th, Tue 13th (9 am EDT = 13:00 UTC is exactly UNTIL)
        assert_eq!(of("Weekdays"), ["2026-10-09T13:00:00+00:00", "2026-10-12T13:00:00+00:00", "2026-10-13T13:00:00+00:00"]);
    }

    fn one_rule(rrule: &str) -> Vec<String> {
        let (from, to) = window();
        let ics = calendar(&format!(
            "BEGIN:VEVENT\r\nUID:r\r\nSUMMARY:Rule\r\nRRULE:{rrule}\r\n\
             DTSTART:20261005T150000Z\r\nDTEND:20261005T153000Z\r\nEND:VEVENT\r\n"
        ));
        parse(&ics, from, to).unwrap().iter().map(|e| e.start.date_naive().to_string()).collect()
    }

    #[test]
    fn a_normal_weekly_rule_still_works() {
        assert_eq!(
            one_rule("FREQ=WEEKLY;BYDAY=MO;COUNT=3"),
            ["2026-10-05", "2026-10-12", "2026-10-19"]
        );
        assert_eq!(one_rule("FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE;COUNT=4"), ["2026-10-05", "2026-10-07", "2026-10-19", "2026-10-21"]);
    }

    #[test]
    fn byday_with_a_multibyte_character_is_ignored() {
        // "€" is three bytes: a split two bytes from the end lands inside it.
        let days = one_rule("FREQ=WEEKLY;BYDAY=€,MO;COUNT=2");
        assert_eq!(days, ["2026-10-05", "2026-10-12"]);
        let days = one_rule("FREQ=WEEKLY;BYDAY=1€;COUNT=2");
        // No usable day: the rule falls back to the start's weekday.
        assert_eq!(days, ["2026-10-05", "2026-10-12"]);
        let _ = one_rule("FREQ=MONTHLY;BYDAY=ü;COUNT=2");
    }

    #[test]
    fn a_huge_interval_is_not_followed() {
        // Too big to follow: the event is shown once.
        assert_eq!(one_rule("FREQ=YEARLY;INTERVAL=4294967295"), ["2026-10-05"]);
        assert_eq!(one_rule("FREQ=MONTHLY;INTERVAL=99999999999999999999"), ["2026-10-05"]);
        assert_eq!(one_rule("FREQ=DAILY;INTERVAL=1000;COUNT=5"), ["2026-10-05"]);
        // Near the end of chrono's calendar the expansion stops instead of panicking.
        for freq in ["DAILY", "WEEKLY", "MONTHLY", "YEARLY"] {
            let rule = Rule::parse(&format!("FREQ={freq};INTERVAL=1000"), None).unwrap();
            let start = NaiveDate::from_ymd_opt(262_000, 1, 1).unwrap().and_hms_opt(0, 0, 0).unwrap();
            let end = NaiveDate::MAX.and_hms_opt(0, 0, 0).unwrap();
            let _ = rule.expand(start, start, end, &|_| false);
        }
    }

    #[test]
    fn a_huge_byday_list_is_capped_and_quick() {
        let list = vec!["MO"; 100_000].join(",");
        let started = std::time::Instant::now();
        assert_eq!(one_rule(&format!("FREQ=MONTHLY;BYDAY={list};COUNT=2")), ["2026-10-05", "2026-10-12"]);
        let nums = (1..100_000).map(|n| (n % 60 - 30).to_string()).collect::<Vec<_>>().join(",");
        let rule = Rule::parse(&format!("FREQ=YEARLY;BYMONTHDAY={nums};BYSETPOS={nums};BYMONTH={nums}"), None).unwrap();
        assert!(rule.by_month_day.len() <= 62 && rule.by_set_pos.len() <= MAX_LIST && rule.by_month.len() <= 12);
        let every = (-53..=53).filter(|n| *n != 0).flat_map(|n| ["MO", "TU", "WE", "TH", "FR", "SA", "SU"].map(|d| format!("{n}{d}"))).collect::<Vec<_>>();
        let rule = Rule::parse(&format!("FREQ=DAILY;BYDAY={}", every.join(",")), None).unwrap();
        assert!(rule.by_day.len() <= MAX_LIST);
        let _ = one_rule(&format!("FREQ=YEARLY;BYDAY={};BYMONTH=1,2,3,4,5,6,7,8,9,10,11,12", every.join(",")));
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }

    #[test]
    fn monthly_and_yearly_rules() {
        let (from, to) = (utc("2026-01-01T00:00:00Z"), utc("2027-12-31T00:00:00Z"));
        let ics = calendar(
            "BEGIN:VEVENT\r\nUID:m\r\nSUMMARY:Second Tuesday\r\nRRULE:FREQ=MONTHLY;BYDAY=2TU;COUNT=3\r\n\
             DTSTART;TZID=Eastern Standard Time:20261013T100000\r\nDTEND;TZID=Eastern Standard Time:20261013T110000\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:l\r\nSUMMARY:Last weekday\r\nRRULE:FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1;COUNT=2\r\n\
             DTSTART;TZID=Eastern Standard Time:20261030T160000\r\nDTEND;TZID=Eastern Standard Time:20261030T170000\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:d\r\nSUMMARY:The 31st\r\nRRULE:FREQ=MONTHLY;BYMONTHDAY=31;COUNT=2\r\n\
             DTSTART;TZID=Eastern Standard Time:20261031T120000\r\nDTEND;TZID=Eastern Standard Time:20261031T130000\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:y\r\nSUMMARY:Review\r\nRRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1FR\r\n\
             DTSTART;TZID=Eastern Standard Time:20261030T090000\r\nDTEND;TZID=Eastern Standard Time:20261030T100000\r\nEND:VEVENT\r\n",
        );
        let events = parse(&ics, from, to).unwrap();
        let days = |s: &str| events.iter().filter(|e| e.subject == s).map(|e| e.start.date_naive().to_string()).collect::<Vec<_>>();
        assert_eq!(days("Second Tuesday"), ["2026-10-13", "2026-11-10", "2026-12-08"]);
        assert_eq!(days("Last weekday"), ["2026-10-30", "2026-11-30"]);
        // November has no 31st.
        assert_eq!(days("The 31st"), ["2026-10-31", "2026-12-31"]);
        assert_eq!(days("Review"), ["2026-10-30", "2027-10-29"]);
    }

    #[test]
    fn other_zones_utc_and_all_day() {
        let (from, to) = window();
        let ics = calendar(
            "BEGIN:VTIMEZONE\r\nTZID:Tokyo Standard Time\r\nBEGIN:STANDARD\r\nDTSTART:16010101T000000\r\n\
             TZOFFSETFROM:+0900\r\nTZOFFSETTO:+0900\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\n\
             BEGIN:VEVENT\r\nUID:t\r\nSUMMARY:Tokyo review\r\nDTSTART;TZID=Tokyo Standard Time:20261022T090000\r\n\
             DTEND;TZID=Tokyo Standard Time:20261022T100000\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:u\r\nSUMMARY:UTC call\r\nDTSTART:20261023T170000Z\r\nDURATION:PT45M\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:w\r\nSUMMARY:Utc named\r\nDTSTART;TZID=UTC:20261023T180000\r\nDTEND;TZID=UTC:20261023T190000\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:h\r\nSUMMARY:Holiday\r\nDTSTART;VALUE=DATE:20261026\r\nDTEND;VALUE=DATE:20261027\r\n\
             X-MICROSOFT-CDO-ALLDAYEVENT:TRUE\r\nTRANSP:TRANSPARENT\r\nEND:VEVENT\r\n",
        );
        let events = parse(&ics, from, to).unwrap();
        let find = |s: &str| events.iter().find(|e| e.subject == s).unwrap();
        assert_eq!(find("Tokyo review").start, utc("2026-10-22T00:00:00Z"));
        assert_eq!(find("UTC call").end, utc("2026-10-23T17:45:00Z"));
        assert_eq!(find("Utc named").start, utc("2026-10-23T18:00:00Z"));
        let holiday = find("Holiday");
        assert!(holiday.all_day && holiday.free);
        assert_eq!(holiday.end - holiday.start, Duration::days(1));
    }

    #[test]
    fn daylight_saving_starts_in_march() {
        let ics = calendar(
            "BEGIN:VEVENT\r\nUID:s\r\nSUMMARY:Spring\r\nRRULE:FREQ=DAILY;COUNT=3\r\n\
             DTSTART;TZID=Eastern Standard Time:20270313T090000\r\nDTEND;TZID=Eastern Standard Time:20270313T100000\r\nEND:VEVENT\r\n",
        );
        let events = parse(&ics, utc("2027-03-01T00:00:00Z"), utc("2027-04-01T00:00:00Z")).unwrap();
        let starts: Vec<String> = events.iter().map(|e| e.start.to_rfc3339()).collect();
        // Clocks go forward on Sunday March 14, 2027.
        assert_eq!(starts, ["2027-03-13T14:00:00+00:00", "2027-03-14T13:00:00+00:00", "2027-03-15T13:00:00+00:00"]);
    }

    /// Years of history: 300 weekly series since 2019 and 3000 single meetings.
    #[test]
    fn a_big_calendar_reads_quickly() {
        let mut body = String::new();
        for i in 0..300 {
            body += &format!(
                "BEGIN:VEVENT\r\nUID:r{i}\r\nSUMMARY:Series {i}\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,WE\r\n\
                 DTSTART;TZID=Eastern Standard Time:20190107T{:02}0000\r\nDTEND;TZID=Eastern Standard Time:20190107T{:02}3000\r\nEND:VEVENT\r\n",
                8 + i % 9,
                8 + i % 9
            );
        }
        for i in 0..3000 {
            body += &format!(
                "BEGIN:VEVENT\r\nUID:s{i}\r\nSUMMARY:One-off {i}\r\nDTSTART;TZID=Eastern Standard Time:2024{:02}{:02}T110000\r\n\
                 DTEND;TZID=Eastern Standard Time:2024{:02}{:02}T113000\r\nEND:VEVENT\r\n",
                1 + i % 12, 1 + i % 28, 1 + i % 12, 1 + i % 28
            );
        }
        let started = std::time::Instant::now();
        let (from, to) = window();
        let events = parse(&calendar(&body), from, to).unwrap();
        assert_eq!(events.len(), 300 * 17);
        assert!(started.elapsed() < std::time::Duration::from_secs(10), "{:?}", started.elapsed());
    }

    #[test]
    fn cancelled_events_are_dropped() {
        let (from, to) = window();
        let ics = calendar(
            "BEGIN:VEVENT\r\nUID:c\r\nSUMMARY:Canceled: Budget review\r\nDTSTART:20261022T150000Z\r\nDTEND:20261022T160000Z\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:c2\r\nSUMMARY:Gone\r\nSTATUS:CANCELLED\r\nDTSTART:20261022T150000Z\r\nDTEND:20261022T160000Z\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:k\r\nSUMMARY:Kept\r\nDTSTART:20261022T150000Z\r\nDTEND:20261022T160000Z\r\nEND:VEVENT\r\n",
        );
        let events = parse(&ics, from, to).unwrap();
        assert_eq!(events.iter().map(|e| e.subject.as_str()).collect::<Vec<_>>(), ["Kept"]);
    }

    #[test]
    fn text_unfolding_and_escapes() {
        // A fold in the middle of a two-byte character, LF line endings, escapes.
        let raw = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:x\nSUMMARY:Caf\u{c3}\n \u{a9} sync\\; R\\&D\\, \\\\ notes\nDTSTART:20261022T150000Z\nEND:VEVENT\nEND:VCALENDAR\n";
        let mut bytes = Vec::new();
        for c in raw.chars() {
            // Write the literal bytes C3 and A9 (split é) rather than their UTF-8 encodings.
            match c {
                '\u{c3}' => bytes.push(0xC3),
                '\u{a9}' => bytes.push(0xA9),
                c => bytes.extend(c.to_string().as_bytes()),
            }
        }
        let (from, to) = window();
        let events = parse(&bytes, from, to).unwrap();
        assert_eq!(events[0].subject, "Café sync; R&D, \\ notes");
    }

    #[test]
    fn not_a_calendar() {
        let (from, to) = window();
        assert!(parse(b"<html><body>Calendar</body></html>", from, to).is_err());
    }

    fn event(subject: &str, start: &str, end: &str) -> Event {
        Event {
            subject: subject.into(),
            start: utc(start),
            end: utc(end),
            all_day: false,
            free: false,
            attendees: Vec::new(),
            description: String::new(),
        }
    }

    #[test]
    fn picking_the_meeting_happening_now() {
        let late = event("Long one running late", "2026-10-21T18:00:00Z", "2026-10-21T19:00:00Z");
        let next = event("Weekly sync", "2026-10-21T19:00:00Z", "2026-10-21T19:30:00Z");
        let mut all_day = event("Holiday", "2026-10-21T04:00:00Z", "2026-10-22T04:00:00Z");
        all_day.all_day = true;
        let mut free = event("Focus time", "2026-10-21T17:00:00Z", "2026-10-21T21:00:00Z");
        free.free = true;
        let events = vec![all_day, free, late, next];
        let at = |t: &str| pick(&events, utc(t)).map(|e| e.subject.as_str());
        // 2:58 pm: the 3:00 meeting overlaps the next half hour more.
        assert_eq!(at("2026-10-21T18:58:00Z"), Some("Weekly sync"));
        // 2:30 pm: the one in progress.
        assert_eq!(at("2026-10-21T18:30:00Z"), Some("Long one running late"));
        // 3:20 pm: still in the sync.
        assert_eq!(at("2026-10-21T19:20:00Z"), Some("Weekly sync"));
        // 4:00 pm: only the free block; used since nothing busy is on.
        assert_eq!(at("2026-10-21T20:00:00Z"), Some("Focus time"));
        // 2:40 am: nothing but the all-day event.
        assert_eq!(at("2026-10-21T06:40:00Z"), None);
        // A calendar published with "Availability only" calls everything "Busy": not a title.
        let busy = vec![event("Busy", "2026-10-21T19:00:00Z", "2026-10-21T19:30:00Z")];
        assert!(pick(&busy, utc("2026-10-21T19:00:00Z")).is_none());
        // 11 minutes early is too early.
        let only = vec![event("Sync", "2026-10-21T19:00:00Z", "2026-10-21T19:30:00Z")];
        assert!(pick(&only, utc("2026-10-21T18:49:00Z")).is_none());
        assert!(pick(&only, utc("2026-10-21T18:51:00Z")).is_some());
    }

    #[test]
    fn whisper_hint_combines_topic_and_event() {
        let mut e = event("Weekly sync", "2026-10-21T19:00:00Z", "2026-10-21T19:30:00Z");
        e.attendees = vec!["Lead Organizer".into(), "Attendee One".into()];
        e.description = "Review the schedule and the budget, then plan the week.".into();
        assert_eq!(
            about("", Some(&e), 200),
            "A meeting about Weekly sync. With Lead Organizer, Attendee One. Review the schedule and the budget, then plan the week."
        );
        assert_eq!(
            about("Product planning: OKRs, KPIs.", Some(&e), 200),
            "A meeting about Product planning: OKRs, KPIs. Weekly sync. With Lead Organizer, Attendee One. Review the schedule and the budget, then plan the week."
        );
        // The topic already names the meeting.
        assert!(about("the weekly sync", Some(&e), 200).starts_with("A meeting about the weekly sync. With"));
        // Without an event it's what it always was.
        assert_eq!(about("OKRs", None, 200), "A meeting about OKRs.");
        assert_eq!(about("", None, 200), "");
        // Never longer than the limit; the topic comes first, then names, then the description.
        let long_topic = "x".repeat(130);
        let hint = about(&long_topic, Some(&e), 200);
        assert!(hint.chars().count() <= 200, "{hint}");
        assert!(hint.contains("Weekly sync.") && hint.contains("Lead Organizer") && !hint.contains("schedule"));
        e.attendees = (0..40).map(|i| format!("Person Number{i}")).collect();
        assert!(about("", Some(&e), 200).chars().count() <= 200);
    }

    #[test]
    fn names_from_outlook() {
        assert_eq!(display_name("Organizer, Lead").as_deref(), Some("Lead Organizer"));
        assert_eq!(display_name("\"Attendee One\"").as_deref(), Some("Attendee One"));
        assert_eq!(display_name("Guest Speaker, Ph.D.").as_deref(), Some("Guest Speaker, Ph.D."));
        assert_eq!(display_name("organizer@example.com"), None);
    }

    #[test]
    fn descriptions_lose_join_details() {
        assert_eq!(
            clean_description("Agenda: shots\n\nJoin Zoom Meeting\nhttps://zoom.us/j/123\nMeeting ID: 123"),
            "Agenda: shots"
        );
        assert_eq!(clean_description("See https://example.com and ask bob@example.com"), "See and ask");
        assert_eq!(clean_description("________________\nMicrosoft Teams meeting"), "");
    }

    #[test]
    fn links_are_checked_and_masked() {
        let ics = "https://outlook.office365.com/owa/calendar/abc@example.com/k3QwXyZtoken123456/calendar.ics";
        assert_eq!(normalize_link(ics).unwrap(), ics);
        assert_eq!(normalize_link(&ics.replace(".ics", ".html")).unwrap(), ics);
        assert_eq!(normalize_link(&ics.replace("https://", "webcal://")).unwrap(), ics);
        assert!(normalize_link("http://example.com/cal.ics").is_err());
        assert!(normalize_link("file:///C:/cal.ics").is_err());
        assert!(normalize_link("").is_err());
        assert_eq!(mask(ics), "outlook.office365.com/…3456");
        assert!(!mask(ics).contains("token"));
    }

    #[test]
    fn durations() {
        assert_eq!(parse_duration("PT1H30M"), Some(Duration::minutes(90)));
        assert_eq!(parse_duration("P1D"), Some(Duration::days(1)));
        assert_eq!(parse_duration("P1W"), Some(Duration::weeks(1)));
        assert_eq!(parse_duration("garbage"), None);
    }
}
