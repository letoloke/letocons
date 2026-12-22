//! Consumption series, missing-day interpolation, aggregation, forecasts, anomaly detection
//! and target evaluation. All functions are pure except the DB-backed convenience wrappers.

use crate::db::Db;
use crate::model::*;
use crate::tariff;
use chrono::{Datelike, Duration, NaiveDate};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub struct DailyPoint {
    pub date: NaiveDate,
    /// Consumption attributed to this date. `None` before the first reading, after the last
    /// reading, or when there is no reading on both sides of the date.
    pub consumption: Option<f64>,
    pub cumulative: Option<f64>,
    pub cumulative_estimated: bool,
    pub consumption_estimated: bool,
    /// Present when the meter was actually read on this date.
    pub reading_id: Option<i64>,
}

/// Build a daily series for `[start, end]` from all readings of a register.
///
/// A reading on date D records the cumulative register value at that date. The daily value for
/// date D is the usage between the reading on D and the next known reading: it is spread evenly
/// over the days between them (linear interpolation of the cumulative value), and every
/// interpolated day is flagged. With this convention a billing period `[start, end)` is exactly
/// the usage between the readings on those two dates. Days from the latest reading onward are
/// never invented; they remain `None` and are the job of the missing-reading reminder.
pub fn daily_series(readings: &[Reading], start: NaiveDate, end: NaiveDate) -> Vec<DailyPoint> {
    let mut sorted: Vec<&Reading> = readings.iter().collect();
    sorted.sort_by_key(|r| r.reading_date);
    sorted.dedup_by_key(|r| r.reading_date);

    let mut known: BTreeMap<NaiveDate, &Reading> = BTreeMap::new();
    for r in &sorted {
        known.insert(r.reading_date, r);
    }
    if known.is_empty() || end < start {
        return (0..=((end - start).num_days().max(0)))
            .map(|i| DailyPoint {
                date: start + Duration::days(i),
                consumption: None,
                cumulative: None,
                cumulative_estimated: false,
                consumption_estimated: false,
                reading_id: None,
            })
            .collect();
    }
    let first = *known.keys().next().unwrap();
    let last = *known.keys().next_back().unwrap();

    let cum_at = |d: NaiveDate| -> Option<(f64, bool, Option<i64>)> {
        if d < first || d > last {
            return None;
        }
        if let Some(r) = known.get(&d) {
            return Some((r.value, false, Some(r.id)));
        }
        // Bracketing readings: previous known before d, next known after d.
        let prev = known.range(..d).next_back().map(|(k, v)| (*k, *v));
        let next = known.range(d..).next().map(|(k, v)| (*k, *v));
        let ((pd, pr), (nd, nr)) = (prev?, next?);
        let span = (nd - pd).num_days() as f64;
        if span <= 0.0 {
            return Some((pr.value, true, None));
        }
        let frac = (d - pd).num_days() as f64 / span;
        Some((pr.value + (nr.value - pr.value) * frac, true, None))
    };

    let n = (end - start).num_days() + 1;
    let mut out = Vec::with_capacity(n.max(0) as usize);
    for i in 0..n {
        let d = start + Duration::days(i);
        let cur = cum_at(d);
        let next = cum_at(d + Duration::days(1));
        let (cumulative, cumulative_estimated, reading_id) = match cur {
            Some((v, e, id)) => (Some(v), e, id),
            None => (None, false, None),
        };
        let (consumption, consumption_estimated) = match (cur, next) {
            (Some((c, ce, _)), Some((n, ne, _))) => (Some((n - c).max(0.0)), ce || ne),
            _ => (None, false),
        };
        out.push(DailyPoint {
            date: d,
            consumption,
            cumulative,
            cumulative_estimated,
            consumption_estimated,
            reading_id,
        });
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Granularity {
    Day,
    Week,
    Month,
}

impl Granularity {
    pub fn label(self) -> &'static str {
        match self {
            Granularity::Day => "Día",
            Granularity::Week => "Semana",
            Granularity::Month => "Mes",
        }
    }
    pub fn next(self) -> Self {
        match self {
            Granularity::Day => Granularity::Week,
            Granularity::Week => Granularity::Month,
            Granularity::Month => Granularity::Day,
        }
    }
    pub fn prev(self) -> Self {
        match self {
            Granularity::Day => Granularity::Month,
            Granularity::Week => Granularity::Day,
            Granularity::Month => Granularity::Week,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct UsageBucket {
    pub start: NaiveDate,
    pub end: NaiveDate,
    pub value: f64,
    pub data_days: usize,
    pub estimated_days: usize,
}

impl UsageBucket {
    pub fn label(&self, gran: Granularity) -> String {
        match gran {
            Granularity::Day => self.start.format("%d %b").to_string(),
            Granularity::Week => format!("{}", self.start.format("%d %b")),
            Granularity::Month => self.start.format("%Y-%m").to_string(),
        }
    }
}

fn bucket_start(d: NaiveDate, gran: Granularity) -> NaiveDate {
    match gran {
        Granularity::Day => d,
        Granularity::Week => d - Duration::days(d.weekday().num_days_from_monday() as i64),
        Granularity::Month => NaiveDate::from_ymd_opt(d.year(), d.month(), 1).unwrap_or(d),
    }
}

fn bucket_end(start: NaiveDate, gran: Granularity) -> NaiveDate {
    match gran {
        Granularity::Day => start,
        Granularity::Week => start + Duration::days(6),
        Granularity::Month => {
            let (ny, nm) = if start.month() == 12 {
                (start.year() + 1, 1)
            } else {
                (start.year(), start.month() + 1)
            };
            NaiveDate::from_ymd_opt(ny, nm, 1).unwrap_or(start + Duration::days(30)) - Duration::days(1)
        }
    }
}

/// Aggregate daily points into day/week/month buckets. Buckets without data are omitted.
pub fn aggregate(points: &[DailyPoint], gran: Granularity) -> Vec<UsageBucket> {
    let mut map: BTreeMap<NaiveDate, UsageBucket> = BTreeMap::new();
    for p in points {
        let Some(v) = p.consumption else { continue };
        let bs = bucket_start(p.date, gran);
        let be = bucket_end(bs, gran);
        let e = map.entry(bs).or_insert(UsageBucket {
            start: bs,
            end: be,
            value: 0.0,
            data_days: 0,
            estimated_days: 0,
        });
        e.value += v;
        e.data_days += 1;
        if p.consumption_estimated {
            e.estimated_days += 1;
        }
    }
    map.into_values().collect()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UsageSummary {
    pub total: f64,
    pub data_days: usize,
    pub estimated_days: usize,
}

/// Sum consumption for dates in `[start, end]` inclusive.
pub fn sum_range(points: &[DailyPoint], start: NaiveDate, end: NaiveDate) -> UsageSummary {
    let mut s = UsageSummary {
        total: 0.0,
        data_days: 0,
        estimated_days: 0,
    };
    for p in points {
        if p.date < start || p.date > end {
            continue;
        }
        if let Some(v) = p.consumption {
            s.total += v;
            s.data_days += 1;
            if p.consumption_estimated {
                s.estimated_days += 1;
            }
        }
    }
    s
}

pub fn month_range(d: NaiveDate) -> (NaiveDate, NaiveDate) {
    let start = NaiveDate::from_ymd_opt(d.year(), d.month(), 1).unwrap_or(d);
    (start, bucket_end(start, Granularity::Month))
}

pub fn week_range(d: NaiveDate) -> (NaiveDate, NaiveDate) {
    let start = bucket_start(d, Granularity::Week);
    (start, start + Duration::days(6))
}

#[derive(Debug, Clone, PartialEq)]
pub struct MissingAlert {
    pub meter_id: i64,
    pub meter_name: String,
    pub registers: Vec<String>,
    pub last_reading: Option<NaiveDate>,
    pub days_missing: i64,
    pub never_read: bool,
}

impl MissingAlert {
    pub fn title(&self) -> String {
        format!("letocons · {} sin lectura", self.meter_name)
    }
    pub fn body(&self) -> String {
        if self.never_read {
            format!("{}: aún no hay lecturas. Registra la primera.", self.meter_name)
        } else {
            let last = self
                .last_reading
                .map(|d| d.format("%d %b %Y").to_string())
                .unwrap_or_else(|| "—".into());
            format!(
                "{}: {} día(s) sin lectura (última: {}). Registros: {}.",
                self.meter_name,
                self.days_missing,
                last,
                self.registers.join(", ")
            )
        }
    }
}

/// Meters that have at least one enabled register with 2+ days without a reading (or a meter
/// created at least 2 days ago that has never been read at all).
pub fn missing_alerts(db: &Db, today: NaiveDate) -> Result<Vec<MissingAlert>> {
    let latest = db.latest_dates_by_register()?;
    let latest_map: BTreeMap<i64, NaiveDate> = latest.into_iter().collect();
    let mut out = Vec::new();
    for meter in db.list_meters(false)? {
        let regs: Vec<Register> = db
            .list_registers(meter.id)?
            .into_iter()
            .filter(|r| r.enabled)
            .collect();
        if regs.is_empty() {
            continue;
        }
        let created_date = chrono::DateTime::parse_from_rfc3339(&meter.created_at)
            .map(|dt| dt.date_naive())
            .ok()
            .or_else(|| parse_date(&meter.created_at))
            .unwrap_or(today);
        let mut overdue: Vec<String> = Vec::new();
        let mut max_days = 0i64;
        let mut last_any: Option<NaiveDate> = None;
        let mut all_never = true;
        for r in &regs {
            match latest_map.get(&r.id) {
                Some(d) => {
                    all_never = false;
                    last_any = Some(last_any.map_or(*d, |x| x.max(*d)));
                    let days = (today - *d).num_days().max(0);
                    if days >= 2 {
                        overdue.push(r.name.clone());
                        max_days = max_days.max(days);
                    }
                }
                None => {
                    if (today - created_date).num_days() >= 2 {
                        overdue.push(r.name.clone());
                    }
                }
            }
        }
        if overdue.is_empty() {
            continue;
        }
        let never_read = all_never;
        out.push(MissingAlert {
            meter_id: meter.id,
            meter_name: meter.name.clone(),
            registers: overdue,
            last_reading: last_any,
            days_missing: if never_read { 0 } else { max_days },
            never_read,
        });
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq)]
pub struct PeriodForecast {
    pub start: NaiveDate,
    pub end: NaiveDate,
    pub to_date: f64,
    pub projected: f64,
    pub elapsed_days: i64,
    pub remaining_days: i64,
    pub basis_days: usize,
    /// Average daily consumption over the last `lookback_days` complete days.
    pub daily_average: f64,
}

/// Project a period total from the trailing average daily consumption. Only days that have a
/// consumption value contribute to the average; complete (non-estimated) days are preferred.
pub fn period_forecast(
    points: &[DailyPoint],
    start: NaiveDate,
    end: NaiveDate,
    today: NaiveDate,
    lookback_days: usize,
) -> Option<PeriodForecast> {
    if today < start {
        return None;
    }
    let effective_today = today.min(end);
    let to_date = sum_range(points, start, effective_today).total;
    let remaining = (end - effective_today).num_days().max(0);
    let basis_start = effective_today - Duration::days(lookback_days.saturating_sub(1) as i64);
    let window_start = basis_start.max(start);

    let mut complete: Vec<f64> = Vec::new();
    let mut all: Vec<f64> = Vec::new();
    for p in points {
        if p.date < window_start || p.date > effective_today {
            continue;
        }
        if let Some(v) = p.consumption {
            all.push(v);
            if !p.consumption_estimated {
                complete.push(v);
            }
        }
    }
    let basis = if !complete.is_empty() { complete } else { all };
    if basis.is_empty() {
        return None;
    }
    let basis_days = basis.len();
    let daily_average = basis.iter().sum::<f64>() / basis_days as f64;
    Some(PeriodForecast {
        start,
        end,
        to_date,
        projected: to_date + daily_average * remaining as f64,
        elapsed_days: (effective_today - start).num_days() + 1,
        remaining_days: remaining,
        basis_days,
        daily_average,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct Anomaly {
    pub date: NaiveDate,
    pub value: f64,
    pub baseline_median: f64,
    pub threshold: f64,
    /// Robust z-score (modified z-score using the median absolute deviation).
    pub score: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct AnomalyOptions {
    pub window_days: usize,
    pub min_baseline_days: usize,
    pub score_threshold: f64,
    pub min_ratio: f64,
}

impl Default for AnomalyOptions {
    fn default() -> Self {
        Self {
            window_days: 28,
            min_baseline_days: 7,
            score_threshold: 3.5,
            min_ratio: 1.25,
        }
    }
}

fn median(sorted: &[f64]) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let n = sorted.len();
    if n % 2 == 1 {
        sorted[n / 2]
    } else {
        (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0
    }
}

/// Flag days whose consumption is an upward outlier relative to the previous `window_days`
/// complete days. Needs at least `min_baseline_days` earlier values.
pub fn detect_anomalies(points: &[DailyPoint], opts: AnomalyOptions) -> Vec<Anomaly> {
    let mut out = Vec::new();
    // (date, value) for complete days only.
    let complete: Vec<(NaiveDate, f64)> = points
        .iter()
        .filter(|p| !p.consumption_estimated)
        .filter_map(|p| p.consumption.map(|v| (p.date, v)))
        .collect();
    for (i, (date, value)) in complete.iter().enumerate() {
        let window_start = *date - Duration::days(opts.window_days as i64);
        let mut baseline: Vec<f64> = complete[..i]
            .iter()
            .filter(|(d, _)| *d > window_start)
            .map(|(_, v)| *v)
            .collect();
        if baseline.len() < opts.min_baseline_days {
            continue;
        }
        baseline.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let med = median(&baseline);
        let mut dev: Vec<f64> = baseline.iter().map(|v| (v - med).abs()).collect();
        dev.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mad = median(&dev);
        // Scale floor protects against a perfectly flat baseline (MAD = 0).
        let scale = (1.4826 * mad).max(med.abs() * 0.10).max(1e-9);
        let score = (*value - med) / scale;
        let threshold = med + opts.score_threshold * scale;
        let jump = *value >= threshold && *value >= med * opts.min_ratio;
        if jump && *value > med {
            out.push(Anomaly {
                date: *date,
                value: *value,
                baseline_median: med,
                threshold,
                score,
            });
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetState {
    Ok,
    Warning,
    Exceeded,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TargetStatus {
    pub target: Target,
    pub meter_id: i64,
    pub register_name: String,
    pub unit: String,
    pub current: f64,
    pub period_start: NaiveDate,
    pub period_end: NaiveDate,
    pub pct: f64,
    pub state: TargetState,
}

impl TargetStatus {
    pub fn metric_unit(&self) -> String {
        match self.target.metric {
            TargetMetric::Usage => self.unit.clone(),
            TargetMetric::Cost => "$".to_string(),
        }
    }
    pub fn target_label(&self) -> String {
        format!(
            "{} · {} {} {}",
            self.register_name,
            self.target.period.label(),
            fmt_num(self.target.amount, 2),
            self.metric_unit()
        )
    }
}

/// Evaluate all enabled targets for the period containing `today`.
pub fn evaluate_targets(db: &Db, today: NaiveDate) -> Result<Vec<TargetStatus>> {
    let mut out = Vec::new();
    for target in db.list_targets()? {
        if !target.enabled {
            continue;
        }
        let Some(reg) = db.get_register(target.register_id)? else {
            continue;
        };
        let Some(meter) = db.get_meter(reg.meter_id)? else {
            continue;
        };
        let (start, end) = match target.period {
            TargetPeriod::Daily => (today, today),
            TargetPeriod::Weekly => week_range(today),
            TargetPeriod::Monthly => month_range(today),
            TargetPeriod::Cycle => match tariff::cycle_for_meter(db, meter.id, today)? {
                Some(c) => (c.start, c.end - Duration::days(1)),
                None => (today, today),
            },
        };
        let current = match target.metric {
            TargetMetric::Usage => {
                let readings = db.list_readings(reg.id)?;
                let pts = daily_series(&readings, start, today);
                sum_range(&pts, start, today).total
            }
            TargetMetric::Cost => tariff::meter_cost_for_range(db, meter.id, start, today)?.total.max(0.0),
        };
        let pct = if target.amount > 0.0 {
            current / target.amount * 100.0
        } else {
            0.0
        };
        let state = if pct >= 100.0 {
            TargetState::Exceeded
        } else if pct >= 90.0 {
            TargetState::Warning
        } else {
            TargetState::Ok
        };
        out.push(TargetStatus {
            target,
            meter_id: meter.id,
            register_name: reg.name,
            unit: meter.kind.default_unit().to_string(),
            current,
            period_start: start,
            period_end: end,
            pct,
            state,
        });
    }
    Ok(out)
}
