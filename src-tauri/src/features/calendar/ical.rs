// Pengurai iCal (.ics) minimal: hanya yang dibutuhkan kalender Zenopod (pengganti node-ical).
// VEVENT (SUMMARY, LOCATION, DESCRIPTION, URL, link Teams, STATUS, UID), DTSTART/DTEND/DURATION
// (UTC, TZID, seharian, waktu lokal), RRULE + EXDATE + RDATE, perubahan satu kejadian (RECURRENCE-ID),
// dan VTIMEZONE (aturan STANDARD/DAYLIGHT) untuk mengubah jam TZID ke waktu sebenarnya.

use chrono::{Datelike, Duration, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Weekday};
use std::collections::HashMap;

// ---------- Baris & komponen ----------

#[derive(Debug, Clone)]
struct Prop {
    name: String,
    params: Vec<(String, String)>,
    value: String,
}

impl Prop {
    fn param(&self, key: &str) -> Option<&str> {
        self.params.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }
}

#[derive(Debug, Default)]
struct Component {
    name: String,
    props: Vec<Prop>,
    children: Vec<Component>,
}

// Baris panjang dilipat: baris yang diawali spasi / tab adalah sambungan baris sebelumnya.
fn unfold(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        if let Some(rest) = raw.strip_prefix([' ', '\t']) {
            if let Some(last) = lines.last_mut() {
                last.push_str(rest);
                continue;
            }
        }
        if !raw.is_empty() {
            lines.push(raw.to_string());
        }
    }
    lines
}

// NAMA;PARAM=nilai;PARAM="nilai: dengan titik dua":isi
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
    let mut current = String::new();
    quoted = false;
    for c in head.chars() {
        match c {
            '"' => quoted = !quoted,
            ';' if !quoted => parts.push(std::mem::take(&mut current)),
            _ => current.push(c),
        }
    }
    parts.push(current);
    let mut parts = parts.into_iter();
    let name = parts.next()?.trim().to_ascii_uppercase();
    let params = parts
        .filter_map(|p| p.split_once('=').map(|(k, v)| (k.trim().to_ascii_uppercase(), v.trim().to_string())))
        .collect();
    Some(Prop { name, params, value: value.to_string() })
}

fn parse_components(text: &str) -> Component {
    let mut stack = vec![Component { name: "ROOT".into(), ..Default::default() }];
    for line in unfold(text) {
        let Some(prop) = parse_line(&line) else { continue };
        match prop.name.as_str() {
            "BEGIN" => stack.push(Component { name: prop.value.trim().to_ascii_uppercase(), ..Default::default() }),
            "END" => {
                // Komponen tanpa pasangan END dibiarkan; yang paling luar tidak pernah ditutup.
                if stack.len() > 1 {
                    let done = stack.pop().unwrap_or_default();
                    if let Some(parent) = stack.last_mut() {
                        parent.children.push(done);
                    }
                }
            }
            _ => {
                if let Some(current) = stack.last_mut() {
                    current.props.push(prop);
                }
            }
        }
    }
    while stack.len() > 1 {
        let done = stack.pop().unwrap_or_default();
        if let Some(parent) = stack.last_mut() {
            parent.children.push(done);
        }
    }
    stack.pop().unwrap_or_default()
}

fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') | Some('N') => out.push('\n'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

// ---------- Waktu ----------

#[derive(Debug, Clone, PartialEq)]
pub enum When {
    // Seharian (VALUE=DATE): tengah malam waktu lokal, seperti node-ical.
    Date(NaiveDate),
    Utc(NaiveDateTime),
    // Tanpa zona ("floating"): waktu lokal komputer.
    Local(NaiveDateTime),
    Zoned(NaiveDateTime, String),
}

impl When {
    fn naive(&self) -> NaiveDateTime {
        match self {
            When::Date(d) => d.and_time(NaiveTime::MIN),
            When::Utc(t) | When::Local(t) | When::Zoned(t, _) => *t,
        }
    }

    fn is_date(&self) -> bool {
        matches!(self, When::Date(_))
    }

    // Jam dinding yang sama di zona yang sama (untuk kejadian berulang).
    fn at(&self, naive: NaiveDateTime) -> When {
        match self {
            When::Date(_) => When::Date(naive.date()),
            When::Utc(_) => When::Utc(naive),
            When::Local(_) => When::Local(naive),
            When::Zoned(_, tz) => When::Zoned(naive, tz.clone()),
        }
    }
}

fn parse_date(value: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(value.get(..8)?, "%Y%m%d").ok()
}

fn parse_when_value(value: &str, tzid: Option<&str>, date_only: bool) -> Option<When> {
    let value = value.trim();
    if date_only || value.len() == 8 {
        return parse_date(value).map(When::Date);
    }
    let (body, utc) = match value.strip_suffix(['Z', 'z']) {
        Some(body) => (body, true),
        None => (value, false),
    };
    let time = NaiveDateTime::parse_from_str(body, "%Y%m%dT%H%M%S").ok()?;
    Some(match (utc, tzid) {
        (true, _) => When::Utc(time),
        (false, Some(tz)) if !tz.is_empty() => When::Zoned(time, tz.trim_matches('"').to_string()),
        _ => When::Local(time),
    })
}

fn parse_when_list(prop: &Prop) -> Vec<When> {
    let date_only = prop.param("VALUE").is_some_and(|v| v.eq_ignore_ascii_case("DATE"));
    prop.value.split(',').filter_map(|v| parse_when_value(v, prop.param("TZID"), date_only)).collect()
}

// P1D, PT1H30M, -PT15M, P2W
fn parse_duration(value: &str) -> Option<Duration> {
    let value = value.trim();
    let (negative, value) = match value.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, value.strip_prefix('+').unwrap_or(value)),
    };
    let value = value.strip_prefix(['P', 'p'])?;
    let mut seconds: i64 = 0;
    let mut number = String::new();
    for c in value.chars() {
        match c.to_ascii_uppercase() {
            'T' => {}
            d if d.is_ascii_digit() => number.push(d),
            unit => {
                let n: i64 = number.parse().ok()?;
                number.clear();
                seconds += n * match unit {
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
    Some(Duration::seconds(if negative { -seconds } else { seconds }))
}

// ---------- Aturan berulang (RRULE) ----------

#[derive(Debug, Clone, Copy, PartialEq)]
enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

#[derive(Debug, Clone)]
struct Rule {
    freq: Freq,
    interval: i64,
    count: Option<usize>,
    until: Option<When>,
    // (urutan, hari): 0 = semua hari itu, 2 = yang kedua, -1 = yang terakhir.
    by_day: Vec<(i32, Weekday)>,
    by_month_day: Vec<i32>,
    by_month: Vec<u32>,
    by_set_pos: Vec<i32>,
    wkst: Weekday,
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

fn numbers<T: std::str::FromStr>(value: &str) -> Vec<T> {
    value.split(',').filter_map(|v| v.trim().trim_start_matches('+').parse().ok()).collect()
}

impl Rule {
    fn parse(text: &str) -> Option<Rule> {
        let mut rule = Rule {
            freq: Freq::Daily,
            interval: 1,
            count: None,
            until: None,
            by_day: Vec::new(),
            by_month_day: Vec::new(),
            by_month: Vec::new(),
            by_set_pos: Vec::new(),
            wkst: Weekday::Mon,
        };
        let mut freq = None;
        for part in text.trim().split(';') {
            let Some((key, value)) = part.split_once('=') else { continue };
            let value = value.trim().to_ascii_uppercase();
            match key.trim().to_ascii_uppercase().as_str() {
                "FREQ" => {
                    freq = Some(match value.as_str() {
                        "DAILY" => Freq::Daily,
                        "WEEKLY" => Freq::Weekly,
                        "MONTHLY" => Freq::Monthly,
                        "YEARLY" => Freq::Yearly,
                        // HOURLY/MINUTELY/SECONDLY: tidak dipakai kalender rapat.
                        _ => return None,
                    })
                }
                "INTERVAL" => rule.interval = value.parse::<i64>().ok().filter(|n| *n > 0)?,
                "COUNT" => rule.count = Some(value.parse().ok()?),
                "UNTIL" => rule.until = Some(parse_when_value(&value, None, false)?),
                "BYDAY" => {
                    for item in value.split(',') {
                        let item = item.trim();
                        let split = item.len().checked_sub(2)?;
                        let day = weekday(&item[split..])?;
                        let n = &item[..split];
                        let n = if n.is_empty() { 0 } else { n.trim_start_matches('+').parse().ok()? };
                        rule.by_day.push((n, day));
                    }
                }
                "BYMONTHDAY" => rule.by_month_day = numbers(&value),
                "BYMONTH" => rule.by_month = numbers(&value),
                "BYSETPOS" => rule.by_set_pos = numbers(&value),
                "WKST" => rule.wkst = weekday(&value).unwrap_or(Weekday::Mon),
                _ => {}
            }
        }
        rule.freq = freq?;
        Some(rule)
    }

    fn day_matches(&self, date: NaiveDate) -> bool {
        let dim = days_in_month(date.year(), date.month()) as i32;
        (self.by_month.is_empty() || self.by_month.contains(&date.month()))
            && (self.by_month_day.is_empty() || self.by_month_day.iter().any(|&d| resolve_day(d, dim) == Some(date.day())))
            && (self.by_day.is_empty() || self.by_day.iter().any(|&(_, w)| w == date.weekday()))
    }

    // Tanggal-tanggal dalam satu bulan menurut BYMONTHDAY / BYDAY (bawaan: tanggal yang sama dengan awal acara).
    fn month_days(&self, year: i32, month: u32, default_day: u32) -> Vec<NaiveDate> {
        let dim = days_in_month(year, month);
        let all = || (1..=dim).filter_map(|d| NaiveDate::from_ymd_opt(year, month, d));
        let mut days: Vec<NaiveDate> = if self.by_month_day.is_empty() && self.by_day.is_empty() {
            NaiveDate::from_ymd_opt(year, month, default_day).into_iter().collect()
        } else {
            all().collect()
        };
        if !self.by_month_day.is_empty() {
            days.retain(|d| self.by_month_day.iter().any(|&n| resolve_day(n, dim as i32) == Some(d.day())));
        }
        if !self.by_day.is_empty() {
            let pool: Vec<NaiveDate> = all().collect();
            days.retain(|d| self.by_day.iter().any(|&(n, w)| nth_match(&pool, *d, n, w)));
        }
        days
    }

    // Kandidat tanggal untuk periode ke-k (hari / minggu / bulan / tahun ke-k sejak awal acara).
    fn period(&self, start: NaiveDate, k: i64) -> (NaiveDate, Vec<NaiveDate>) {
        let step = k * self.interval;
        let mut days = match self.freq {
            Freq::Daily => {
                let day = start + Duration::days(step);
                return (day, if self.day_matches(day) { vec![day] } else { Vec::new() });
            }
            Freq::Weekly => {
                let back = (start.weekday().num_days_from_monday() + 7 - self.wkst.num_days_from_monday()) % 7;
                let week = start - Duration::days(back as i64) + Duration::weeks(step);
                let mut days: Vec<NaiveDate> = if self.by_day.is_empty() {
                    vec![week + Duration::days(back as i64)]
                } else {
                    self.by_day
                        .iter()
                        .map(|&(_, w)| {
                            let offset = (w.num_days_from_monday() + 7 - self.wkst.num_days_from_monday()) % 7;
                            week + Duration::days(offset as i64)
                        })
                        .collect()
                };
                days.retain(|d| self.by_month.is_empty() || self.by_month.contains(&d.month()));
                let first = week;
                days.sort();
                days.dedup();
                return (first, self.set_pos(days));
            }
            Freq::Monthly => {
                let (year, month) = add_months(start.year(), start.month(), step);
                let mut days = self.month_days(year, month, start.day());
                days.retain(|d| self.by_month.is_empty() || self.by_month.contains(&d.month()));
                days
            }
            Freq::Yearly => {
                let year = start.year() + step as i32;
                if !self.by_month.is_empty() {
                    let mut months = self.by_month.clone();
                    months.sort();
                    months.iter().filter(|m| (1..=12).contains(*m)).flat_map(|&m| self.month_days(year, m, start.day())).collect()
                } else if !self.by_day.is_empty() && self.by_month_day.is_empty() {
                    // BYDAY tanpa BYMONTH: urutan dihitung dalam setahun (mis. 20MO = Senin ke-20).
                    let pool: Vec<NaiveDate> = (1..=12).flat_map(|m| (1..=days_in_month(year, m)).filter_map(move |d| NaiveDate::from_ymd_opt(year, m, d))).collect();
                    pool.iter().copied().filter(|d| self.by_day.iter().any(|&(n, w)| nth_match(&pool, *d, n, w))).collect()
                } else if !self.by_month_day.is_empty() {
                    (1..=12).flat_map(|m| self.month_days(year, m, start.day())).collect()
                } else {
                    NaiveDate::from_ymd_opt(year, start.month(), start.day()).into_iter().collect()
                }
            }
        };
        days.sort();
        days.dedup();
        let first = days.first().copied().unwrap_or_else(|| match self.freq {
            Freq::Monthly => {
                let (y, m) = add_months(start.year(), start.month(), step);
                NaiveDate::from_ymd_opt(y, m, 1).unwrap_or(start)
            }
            _ => NaiveDate::from_ymd_opt(start.year() + step as i32, 1, 1).unwrap_or(start),
        });
        (first, self.set_pos(days))
    }

    fn set_pos(&self, days: Vec<NaiveDate>) -> Vec<NaiveDate> {
        if self.by_set_pos.is_empty() {
            return days;
        }
        let len = days.len() as i32;
        let mut picked: Vec<NaiveDate> = self
            .by_set_pos
            .iter()
            .filter_map(|&p| {
                let index = if p > 0 { p - 1 } else { len + p };
                (0..len).contains(&index).then(|| days[index as usize])
            })
            .collect();
        picked.sort();
        picked.dedup();
        picked
    }

    // Kejadian (jam dinding) sejak `start` sampai kejadian pertama yang mulai setelah `limit`.
    // COUNT dihitung dari awal acara; `beyond_until` memeriksa UNTIL (perlu zona waktu).
    fn occurrences(&self, start: NaiveDateTime, limit: NaiveDateTime, beyond_until: &dyn Fn(NaiveDateTime) -> bool) -> Vec<NaiveDateTime> {
        let mut out = Vec::new();
        let mut produced = 0usize;
        // Batas aman: acara harian puluhan tahun tetap selesai cepat.
        for k in 0..40_000 {
            let (first, days) = self.period(start.date(), k);
            if first > limit.date() + Duration::days(7) {
                break;
            }
            for day in days {
                let at = day.and_time(start.time());
                if at < start {
                    continue;
                }
                if beyond_until(at) || self.count.is_some_and(|c| produced >= c) {
                    return out;
                }
                produced += 1;
                if at > limit {
                    return out;
                }
                out.push(at);
            }
        }
        out
    }
}

fn days_in_month(year: i32, month: u32) -> u32 {
    let (y, m) = add_months(year, month, 1);
    NaiveDate::from_ymd_opt(y, m, 1)
        .and_then(|next| next.pred_opt())
        .map(|d| d.day())
        .unwrap_or(30)
}

fn add_months(year: i32, month: u32, add: i64) -> (i32, u32) {
    let total = year as i64 * 12 + (month as i64 - 1) + add;
    (total.div_euclid(12) as i32, (total.rem_euclid(12) + 1) as u32)
}

// -1 = hari terakhir bulan itu.
fn resolve_day(n: i32, dim: i32) -> Option<u32> {
    let day = if n > 0 { n } else { dim + 1 + n };
    (n != 0 && (1..=dim).contains(&day)).then_some(day as u32)
}

// Apakah `date` adalah hari `w` ke-n (n < 0 dari belakang; 0 = semua) dalam `pool` (sebulan / setahun).
fn nth_match(pool: &[NaiveDate], date: NaiveDate, n: i32, w: Weekday) -> bool {
    if date.weekday() != w {
        return false;
    }
    if n == 0 {
        return true;
    }
    let same: Vec<&NaiveDate> = pool.iter().filter(|d| d.weekday() == w).collect();
    let index = if n > 0 { n - 1 } else { same.len() as i32 + n };
    index >= 0 && same.get(index as usize).is_some_and(|d| **d == date)
}

// ---------- Zona waktu (VTIMEZONE) ----------

#[derive(Debug)]
struct Observance {
    start: NaiveDateTime,
    from: i64,
    to: i64,
    rule: Option<Rule>,
    rdates: Vec<NaiveDateTime>,
}

#[derive(Debug, Default)]
pub struct Zones {
    zones: HashMap<String, Vec<Observance>>,
}

// "+0700" / "-0530" / "+070000" → detik.
fn parse_offset(value: &str) -> Option<i64> {
    let value = value.trim();
    let sign = match value.chars().next()? {
        '+' => 1,
        '-' => -1,
        _ => return None,
    };
    let digits = &value[1..];
    let h: i64 = digits.get(0..2)?.parse().ok()?;
    let m: i64 = digits.get(2..4)?.parse().ok()?;
    let s: i64 = digits.get(4..6).and_then(|s| s.parse().ok()).unwrap_or(0);
    Some(sign * (h * 3600 + m * 60 + s))
}

// Zona tanpa VTIMEZONE di file: zona umum tanpa musim panas. Zona lain = waktu lokal komputer.
fn fixed_offset(tzid: &str) -> Option<i64> {
    let hours = match tzid {
        "UTC" | "GMT" | "Etc/UTC" | "Etc/GMT" | "Z" | "Africa/Abidjan" => 0.0,
        "Asia/Jakarta" | "Asia/Pontianak" | "Asia/Bangkok" | "Asia/Ho_Chi_Minh" | "Asia/Saigon" | "SE Asia Standard Time" => 7.0,
        "Asia/Makassar" | "Asia/Ujung_Pandang" | "Asia/Singapore" | "Asia/Kuala_Lumpur" | "Asia/Manila" | "Asia/Shanghai"
        | "Asia/Hong_Kong" | "Asia/Taipei" | "Australia/Perth" | "Singapore Standard Time" | "China Standard Time" => 8.0,
        "Asia/Jayapura" | "Asia/Tokyo" | "Asia/Seoul" | "Tokyo Standard Time" | "Korea Standard Time" => 9.0,
        "Asia/Kolkata" | "Asia/Calcutta" | "India Standard Time" => 5.5,
        "Asia/Dubai" | "Arabian Standard Time" => 4.0,
        "Asia/Riyadh" | "Arab Standard Time" => 3.0,
        _ => return None,
    };
    Some((hours * 3600.0) as i64)
}

impl Zones {
    fn from_calendar(root: &Component) -> Zones {
        let mut zones = HashMap::new();
        for tz in all(root, "VTIMEZONE") {
            let Some(id) = tz.props.iter().find(|p| p.name == "TZID").map(|p| p.value.trim().to_string()) else { continue };
            let mut list = Vec::new();
            for obs in tz.children.iter().filter(|c| c.name == "STANDARD" || c.name == "DAYLIGHT") {
                let get = |name: &str| obs.props.iter().find(|p| p.name == name);
                let Some(to) = get("TZOFFSETTO").and_then(|p| parse_offset(&p.value)) else { continue };
                let from = get("TZOFFSETFROM").and_then(|p| parse_offset(&p.value)).unwrap_or(to);
                let start = get("DTSTART").and_then(|p| parse_when_value(&p.value, None, false)).map(|w| w.naive());
                let start = start.unwrap_or_else(|| NaiveDate::from_ymd_opt(1970, 1, 1).unwrap_or_default().and_time(NaiveTime::MIN));
                let rule = get("RRULE").and_then(|p| Rule::parse(&p.value));
                let rdates = obs.props.iter().filter(|p| p.name == "RDATE").flat_map(parse_when_list).map(|w| w.naive()).collect();
                list.push(Observance { start, from, to, rule, rdates });
            }
            if !list.is_empty() {
                zones.insert(id, list);
            }
        }
        Zones { zones }
    }

    // Selisih UTC (detik) yang berlaku pada jam dinding `local` di zona `tzid`.
    fn offset(&self, tzid: &str, local: NaiveDateTime) -> Option<i64> {
        let Some(list) = self.zones.get(tzid) else { return fixed_offset(tzid) };
        let mut best: Option<(NaiveDateTime, i64)> = None;
        for obs in list {
            let mut onsets = vec![obs.start];
            onsets.extend(obs.rdates.iter().copied());
            if let Some(rule) = &obs.rule {
                // Perpindahan pada tahun ini dan tahun lalu cukup untuk mencari yang terakhir.
                for year in [local.year() - 1, local.year()] {
                    let k = (year - obs.start.year()) as i64;
                    if k < 0 || rule.freq != Freq::Yearly || k % rule.interval != 0 {
                        continue;
                    }
                    let (_, days) = rule.period(obs.start.date(), k / rule.interval);
                    for day in days {
                        let at = day.and_time(obs.start.time());
                        let ended = match &rule.until {
                            Some(When::Utc(until)) => at - Duration::seconds(obs.from) > *until,
                            Some(other) => at > other.naive(),
                            None => false,
                        };
                        if at >= obs.start && !ended {
                            onsets.push(at);
                        }
                    }
                }
            }
            for onset in onsets {
                if onset <= local && best.is_none_or(|(at, _)| onset > at) {
                    best = Some((onset, obs.to));
                }
            }
        }
        // Sebelum perpindahan pertama: offset asal dari aturan paling awal.
        best.map(|(_, to)| to).or_else(|| list.iter().min_by_key(|o| o.start).map(|o| o.from))
    }

    // Waktu → milidetik sejak epoch.
    pub fn ms(&self, when: &When) -> i64 {
        let local = |t: NaiveDateTime| {
            Local
                .from_local_datetime(&t)
                .earliest()
                .map(|d| d.timestamp_millis())
                .unwrap_or_else(|| t.and_utc().timestamp_millis())
        };
        match when {
            When::Date(d) => local(d.and_time(NaiveTime::MIN)),
            When::Utc(t) => t.and_utc().timestamp_millis(),
            When::Local(t) => local(*t),
            When::Zoned(t, tz) => match self.offset(tz, *t) {
                Some(offset) => (*t - Duration::seconds(offset)).and_utc().timestamp_millis(),
                None => local(*t),
            },
        }
    }
}

fn all<'a>(component: &'a Component, name: &str) -> Vec<&'a Component> {
    let mut out = Vec::new();
    for child in &component.children {
        if child.name == name {
            out.push(child);
        }
        out.extend(all(child, name));
    }
    out
}

// ---------- Acara ----------

#[derive(Debug, Clone, Default)]
pub struct Event {
    pub uid: Option<String>,
    pub summary: String,
    pub location: String,
    pub description: String,
    pub url: String,
    pub teams: String,
    pub cancelled: bool,
    start: Option<When>,
    end: Option<When>,
    duration: Option<Duration>,
    rrule: Option<String>,
    exdates: Vec<When>,
    rdates: Vec<When>,
    recurrence_id: Option<When>,
}

impl Event {
    fn from_component(c: &Component) -> Event {
        let mut e = Event::default();
        for p in &c.props {
            let first = || parse_when_list(p).into_iter().next();
            match p.name.as_str() {
                "UID" => e.uid = Some(p.value.trim().to_string()),
                "SUMMARY" => e.summary = unescape(&p.value),
                "LOCATION" => e.location = unescape(&p.value),
                "DESCRIPTION" => e.description = unescape(&p.value),
                "URL" => e.url = unescape(&p.value),
                "X-MICROSOFT-SKYPETEAMSMEETINGURL" | "MICROSOFT-SKYPETEAMSMEETINGURL" => e.teams = unescape(&p.value),
                "STATUS" => e.cancelled = p.value.trim().eq_ignore_ascii_case("CANCELLED"),
                "DTSTART" => e.start = first(),
                "DTEND" => e.end = first(),
                "DURATION" => e.duration = parse_duration(&p.value),
                "RRULE" => e.rrule = Some(p.value.clone()),
                "EXDATE" => e.exdates.extend(parse_when_list(p)),
                "RDATE" => e.rdates.extend(parse_when_list(p)),
                "RECURRENCE-ID" => e.recurrence_id = first(),
                _ => {}
            }
        }
        e
    }

    // Panjang acara: DTEND, DURATION, atau bawaan (seharian = 1 hari, berjam = 0).
    fn length(&self, zones: &Zones, start: &When) -> Duration {
        match (&self.end, self.duration) {
            (Some(When::Date(end)), _) if start.is_date() => *end - start.naive().date(),
            (Some(end), _) => Duration::milliseconds(zones.ms(end) - zones.ms(start)),
            (None, Some(d)) => d,
            (None, None) if start.is_date() => Duration::days(1),
            _ => Duration::zero(),
        }
    }
}

// Satu kejadian acara: waktu (ms), seharian atau tidak, acara sumbernya (bisa perubahan satu kejadian)
// dan acara induknya.
pub struct Instance<'a> {
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub source: &'a Event,
    pub parent: &'a Event,
}

pub struct Calendar {
    pub events: Vec<Event>,
    pub zones: Zones,
}

pub fn parse(text: &str) -> Calendar {
    let root = parse_components(text);
    let zones = Zones::from_calendar(&root);
    let events = all(&root, "VEVENT").into_iter().map(Event::from_component).collect();
    Calendar { events, zones }
}

impl Calendar {
    fn end_of(&self, start: &When, length: Duration) -> i64 {
        match start {
            When::Date(d) => self.zones.ms(&When::Date(*d + Duration::days(length.num_days()))),
            other => self.zones.ms(other) + length.num_milliseconds(),
        }
    }

    // Semua kejadian yang beririsan dengan [from, to] (ms). Kejadian yang sudah berjalan sebelum `from` ikut.
    pub fn instances(&self, from: i64, to: i64) -> Vec<Instance<'_>> {
        let zones = &self.zones;
        let overrides: Vec<&Event> = self.events.iter().filter(|e| e.recurrence_id.is_some()).collect();
        let mut out = Vec::new();
        for event in &self.events {
            if event.cancelled || (event.recurrence_id.is_some() && event.rrule.is_none()) {
                continue;
            }
            let Some(start) = &event.start else { continue };
            let length = event.length(zones, start);
            let Some(rrule) = &event.rrule else {
                out.push(Instance { start: zones.ms(start), end: self.end_of(start, length), all_day: start.is_date(), source: event, parent: event });
                continue;
            };
            // Aturan rusak / tidak didukung: lewati acara ini saja.
            let Some(rule) = Rule::parse(rrule) else { continue };
            let limit_ms = to + 86_400_000;
            let limit = chrono::DateTime::from_timestamp_millis(limit_ms).map(|d| d.naive_utc() + Duration::days(1)).unwrap_or(start.naive());
            let until = rule.until.clone();
            let beyond = |at: NaiveDateTime| match &until {
                None => false,
                Some(When::Date(d)) => at.date() > *d,
                Some(u) if start.is_date() => at.date() > u.naive().date(),
                Some(u) => zones.ms(&start.at(at)) > zones.ms(u),
            };
            let mut times = rule.occurrences(start.naive(), limit, &beyond);
            times.extend(event.rdates.iter().map(|r| r.naive()));
            times.sort();
            times.dedup();
            let same = |a: &When, b: &When| {
                if start.is_date() || a.is_date() || b.is_date() {
                    a.naive().date() == b.naive().date()
                } else {
                    zones.ms(a) == zones.ms(b)
                }
            };
            for at in times {
                let original = start.at(at);
                if event.exdates.iter().any(|x| same(x, &original)) {
                    continue;
                }
                let changed = overrides
                    .iter()
                    .find(|o| o.uid == event.uid && o.recurrence_id.as_ref().is_some_and(|r| same(r, &original)));
                match changed {
                    Some(o) if o.cancelled => {}
                    Some(o) => {
                        let ostart = o.start.clone().unwrap_or_else(|| original.clone());
                        let olength = if o.end.is_some() || o.duration.is_some() { o.length(zones, &ostart) } else { length };
                        out.push(Instance { start: zones.ms(&ostart), end: self.end_of(&ostart, olength), all_day: ostart.is_date(), source: o, parent: event });
                    }
                    None => {
                        let begin = zones.ms(&original);
                        if begin > to {
                            continue;
                        }
                        out.push(Instance { start: begin, end: self.end_of(&original, length), all_day: start.is_date(), source: event, parent: event });
                    }
                }
            }
        }
        out.retain(|i| i.end > from && i.start < to);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(text: &str) -> i64 {
        NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").unwrap().and_utc().timestamp_millis()
    }

    fn rule_dates(rule: &str, start: &str, count: usize) -> Vec<String> {
        let rule = Rule::parse(rule).unwrap();
        let start = NaiveDateTime::parse_from_str(start, "%Y-%m-%d %H:%M").unwrap();
        let limit = start + Duration::days(3660);
        rule.occurrences(start, limit, &|_| false).into_iter().take(count).map(|d| d.format("%Y-%m-%d").to_string()).collect()
    }

    #[test]
    fn baris_dilipat_dan_parameter_berkutip() {
        let cal = parse("BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nSUMMARY:Rapat\r\n  panjang\\, sekali\r\nLOCATION;ALTREP=\"http://a:b\":Ruang\\nA\r\nDTSTART:20240105T020000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n");
        assert_eq!(cal.events.len(), 1);
        assert_eq!(cal.events[0].summary, "Rapat panjang, sekali");
        assert_eq!(cal.events[0].location, "Ruang\nA");
    }

    #[test]
    fn durasi() {
        assert_eq!(parse_duration("PT1H30M"), Some(Duration::minutes(90)));
        assert_eq!(parse_duration("P1D"), Some(Duration::days(1)));
        assert_eq!(parse_duration("P2W"), Some(Duration::weeks(2)));
        assert_eq!(parse_duration("-PT15M"), Some(Duration::minutes(-15)));
    }

    #[test]
    fn aturan_berulang() {
        assert_eq!(rule_dates("FREQ=WEEKLY;BYDAY=MO,WE", "2024-01-01 09:00", 4), ["2024-01-01", "2024-01-03", "2024-01-08", "2024-01-10"]);
        assert_eq!(rule_dates("FREQ=WEEKLY;INTERVAL=2;BYDAY=TU", "2024-01-02 09:00", 3), ["2024-01-02", "2024-01-16", "2024-01-30"]);
        assert_eq!(rule_dates("FREQ=MONTHLY;BYDAY=-1FR", "2024-01-26 09:00", 3), ["2024-01-26", "2024-02-23", "2024-03-29"]);
        assert_eq!(rule_dates("FREQ=MONTHLY;BYDAY=2TU", "2024-01-09 09:00", 2), ["2024-01-09", "2024-02-13"]);
        assert_eq!(rule_dates("FREQ=MONTHLY;BYMONTHDAY=31", "2024-01-31 09:00", 3), ["2024-01-31", "2024-03-31", "2024-05-31"]);
        assert_eq!(rule_dates("FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1", "2024-01-31 09:00", 3), ["2024-01-31", "2024-02-29", "2024-03-29"]);
        assert_eq!(rule_dates("FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU", "2024-03-31 01:00", 2), ["2024-03-31", "2025-03-30"]);
        assert_eq!(rule_dates("FREQ=YEARLY", "2024-02-29 00:00", 2), ["2024-02-29", "2028-02-29"]);
        assert_eq!(rule_dates("FREQ=DAILY;COUNT=3", "2024-01-01 09:00", 10).len(), 3);
        assert_eq!(rule_dates("FREQ=DAILY;INTERVAL=3;BYDAY=MO", "2024-01-01 09:00", 2), ["2024-01-01", "2024-01-22"]);
        assert!(Rule::parse("FREQ=HOURLY").is_none());
    }

    #[test]
    fn zona_waktu_dari_vtimezone() {
        let text = "BEGIN:VCALENDAR\nBEGIN:VTIMEZONE\nTZID:Europe/Berlin\nBEGIN:DAYLIGHT\nTZOFFSETFROM:+0100\nTZOFFSETTO:+0200\nDTSTART:19700329T020000\nRRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU\nEND:DAYLIGHT\nBEGIN:STANDARD\nTZOFFSETFROM:+0200\nTZOFFSETTO:+0100\nDTSTART:19701025T030000\nRRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU\nEND:STANDARD\nEND:VTIMEZONE\nBEGIN:VEVENT\nUID:a\nDTSTART;TZID=Europe/Berlin:20240115T100000\nDTEND;TZID=Europe/Berlin:20240115T110000\nEND:VEVENT\nBEGIN:VEVENT\nUID:b\nDTSTART;TZID=Europe/Berlin:20240715T100000\nEND:VEVENT\nBEGIN:VEVENT\nUID:c\nDTSTART;TZID=Asia/Jakarta:20240715T100000\nEND:VEVENT\nEND:VCALENDAR\n";
        let cal = parse(text);
        let list = cal.instances(utc("2024-01-01 00:00"), utc("2024-12-31 00:00"));
        let by = |uid: &str| list.iter().find(|i| i.source.uid.as_deref() == Some(uid)).unwrap();
        assert_eq!(by("a").start, utc("2024-01-15 09:00"));
        assert_eq!(by("a").end, utc("2024-01-15 10:00"));
        assert_eq!(by("b").start, utc("2024-07-15 08:00"));
        assert_eq!(by("c").start, utc("2024-07-15 03:00"));
    }

    #[test]
    fn berulang_dengan_exdate_dan_perubahan() {
        let text = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:standup\nSUMMARY:Standup\nDTSTART:20240101T020000Z\nDTEND:20240101T021500Z\nRRULE:FREQ=DAILY;UNTIL=20240105T020000Z\nEXDATE:20240103T020000Z\nEND:VEVENT\nBEGIN:VEVENT\nUID:standup\nRECURRENCE-ID:20240102T020000Z\nSUMMARY:Standup (pindah)\nDTSTART:20240102T050000Z\nDTEND:20240102T053000Z\nEND:VEVENT\nBEGIN:VEVENT\nUID:standup\nRECURRENCE-ID:20240104T020000Z\nSTATUS:CANCELLED\nDTSTART:20240104T020000Z\nEND:VEVENT\nEND:VCALENDAR\n";
        let cal = parse(text);
        let list = cal.instances(utc("2023-12-01 00:00"), utc("2024-02-01 00:00"));
        let got: Vec<(i64, &str)> = list.iter().map(|i| (i.start, i.source.summary.as_str())).collect();
        assert_eq!(got, vec![(utc("2024-01-01 02:00"), "Standup"), (utc("2024-01-02 05:00"), "Standup (pindah)"), (utc("2024-01-05 02:00"), "Standup")]);
        assert_eq!(list[1].end, utc("2024-01-02 05:30"));
    }

    #[test]
    fn seharian_memakai_tengah_malam_lokal() {
        let cal = parse("BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:libur\nDTSTART;VALUE=DATE:20240817\nEND:VEVENT\nEND:VCALENDAR\n");
        let list = cal.instances(utc("2024-08-01 00:00"), utc("2024-09-01 00:00"));
        let day = |d: u32| Local.from_local_datetime(&NaiveDate::from_ymd_opt(2024, 8, d).unwrap().and_time(NaiveTime::MIN)).unwrap().timestamp_millis();
        assert_eq!(list.len(), 1);
        assert!(list[0].all_day);
        assert_eq!((list[0].start, list[0].end), (day(17), day(18)));
    }

    #[test]
    fn jendela_waktu_dan_count() {
        let cal = parse("BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:w\nDTSTART:20200106T010000Z\nDTEND:20200106T020000Z\nRRULE:FREQ=WEEKLY;COUNT=10\nEND:VEVENT\nBEGIN:VEVENT\nUID:x\nDTSTART:20200106T010000Z\nRRULE:FREQ=WEEKLY\nEND:VEVENT\nEND:VCALENDAR\n");
        let list = cal.instances(utc("2024-01-01 00:00"), utc("2024-01-15 00:00"));
        assert!(list.iter().all(|i| i.source.uid.as_deref() == Some("x")));
        assert_eq!(list.iter().map(|i| i.start).collect::<Vec<_>>(), vec![utc("2024-01-01 01:00"), utc("2024-01-08 01:00")]);
    }
}
