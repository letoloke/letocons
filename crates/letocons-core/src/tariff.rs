//! Billing cycles and cost calculation.
//!
//! A meter's cost is built from:
//!  * consumption registers (role = consumption), priced with block tiers or a flat rate,
//!  * export registers (role = export), credited at `feed_in_price` per unit,
//!  * tax (`tax_pct`) on the consumption energy cost,
//!  * a fixed charge per billing cycle whose start date falls inside the queried range (DAP for
//!    the CFE default).
//!
//! Block tiers are cumulative: 350 kWh at $1.010, next 450 kWh at $1.171, next 400 kWh at
//! $1.505, remainder at $4.016 is represented as `up_to = 350, 800, 1200, None`.

use crate::analysis::{daily_series, sum_range};
use crate::db::Db;
use crate::model::*;
use chrono::{Duration, NaiveDate};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cycle {
    /// Inclusive start.
    pub start: NaiveDate,
    /// Exclusive end.
    pub end: NaiveDate,
}

impl Cycle {
    pub fn contains(&self, d: NaiveDate) -> bool {
        d >= self.start && d < self.end
    }
    pub fn last_day(&self) -> NaiveDate {
        self.end - Duration::days(1)
    }
}

/// Fixed-length cycle containing `date`, computed from the tariff anchor.
pub fn fixed_cycle(tariff: &Tariff, date: NaiveDate) -> Cycle {
    let days = tariff.cycle_days.max(1);
    let diff = (date - tariff.cycle_anchor).num_days();
    let k = diff.div_euclid(days);
    let start = tariff.cycle_anchor + Duration::days(k * days);
    Cycle {
        start,
        end: start + Duration::days(days),
    }
}

/// Cycle containing `date`: an explicit billing period wins over the fixed-length cycle.
pub fn cycle_for(tariff: &Tariff, periods: &[BillingPeriod], date: NaiveDate) -> Cycle {
    for p in periods {
        if date >= p.start_date && date < p.end_date {
            return Cycle {
                start: p.start_date,
                end: p.end_date,
            };
        }
    }
    fixed_cycle(tariff, date)
}

pub fn cycle_for_meter(db: &Db, meter_id: i64, date: NaiveDate) -> Result<Option<Cycle>> {
    let Some(tariff) = db.get_tariff(meter_id)? else {
        return Ok(None);
    };
    let periods = db.list_billing_periods(meter_id)?;
    Ok(Some(cycle_for(&tariff, &periods, date)))
}

/// Cost of `amount` units starting when `used_before` units were already consumed in this cycle.
pub fn allocate_blocks(blocks: &[TariffBlock], used_before: f64, amount: f64) -> f64 {
    if amount <= 0.0 {
        return 0.0;
    }
    if blocks.is_empty() {
        return 0.0;
    }
    let mut remaining = amount;
    let mut cost = 0.0;
    let mut prev_cap = 0.0f64;
    let last_price = blocks.last().map(|b| b.price).unwrap_or(0.0);
    for b in blocks {
        let Some(up_to) = b.up_to else {
            cost += remaining * b.price;
            remaining = 0.0;
            break;
        };
        let width_end = up_to.max(prev_cap);
        let cap_left = (width_end - used_before.max(prev_cap)).max(0.0);
        let slice = remaining.min(cap_left);
        cost += slice * b.price;
        remaining -= slice;
        prev_cap = width_end;
        if remaining <= 0.0 {
            break;
        }
    }
    if remaining > 0.0 {
        // Beyond the last finite block: the final block is the overflow price.
        cost += remaining * last_price;
    }
    cost
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CostBreakdown {
    pub usage: f64,
    pub energy: f64,
    pub tax: f64,
    pub fixed: f64,
    /// Feed-in credit (positive amount subtracted from the total).
    pub credit: f64,
    pub total: f64,
    /// Energy + tax − credit allocated to each day in the range. Fixed charges are not daily.
    pub by_day: BTreeMap<NaiveDate, f64>,
    pub cycles: Vec<Cycle>,
}

impl CostBreakdown {
    pub fn day_total(&self, date: NaiveDate) -> f64 {
        self.by_day.get(&date).copied().unwrap_or(0.0)
    }
}

/// Full cost breakdown for a meter over `[start, end]` inclusive.
pub fn meter_cost_for_range(db: &Db, meter_id: i64, start: NaiveDate, end: NaiveDate) -> Result<CostBreakdown> {
    let mut out = CostBreakdown::default();
    if end < start {
        return Ok(out);
    }
    let Some(tariff) = db.get_tariff(meter_id)? else {
        return Ok(out);
    };
    let periods = db.list_billing_periods(meter_id)?;
    let cycles = cycles_in_range(&tariff, &periods, start, end);
    if cycles.is_empty() {
        return Ok(out);
    }
    out.cycles = cycles.clone();
    let earliest = cycles.iter().map(|c| c.start).min().unwrap_or(start);

    let regs = db.list_registers(meter_id)?;
    let consumption_regs: Vec<&Register> = regs
        .iter()
        .filter(|r| r.enabled && r.role == RegisterRole::Consumption)
        .collect();
    let export_regs: Vec<&Register> = regs
        .iter()
        .filter(|r| r.enabled && r.role == RegisterRole::Export)
        .collect();

    // Aggregate all consumption registers into one daily series (tiers apply to the meter).
    let mut consumption_by_day: BTreeMap<NaiveDate, Option<f64>> = BTreeMap::new();
    let mut export_by_day: BTreeMap<NaiveDate, Option<f64>> = BTreeMap::new();
    for r in &consumption_regs {
        let readings = db.list_readings(r.id)?;
        for p in daily_series(&readings, earliest, end) {
            let e = consumption_by_day.entry(p.date).or_insert(Some(0.0));
            *e = match (*e, p.consumption) {
                (Some(a), Some(b)) => Some(a + b),
                _ => None,
            };
        }
    }
    for r in &export_regs {
        let readings = db.list_readings(r.id)?;
        for p in daily_series(&readings, earliest, end) {
            let e = export_by_day.entry(p.date).or_insert(Some(0.0));
            *e = match (*e, p.consumption) {
                (Some(a), Some(b)) => Some(a + b),
                _ => None,
            };
        }
    }

    let tax_rate = tariff.tax_pct / 100.0;
    let feed_in_price = tariff.feed_in_price.unwrap_or(0.0);

    for c in &cycles {
        let mut used_before = 0.0f64;
        let mut d = c.start;
        while d < c.end && d <= end {
            let day_use = consumption_by_day.get(&d).copied().flatten();
            let day_export = export_by_day.get(&d).copied().flatten().unwrap_or(0.0);
            if let Some(kwh) = day_use {
                let energy = match tariff.kind {
                    TariffKind::Block => allocate_blocks(&tariff.blocks, used_before, kwh),
                    TariffKind::Flat => tariff.flat_price.unwrap_or(0.0) * kwh,
                };
                if d >= start {
                    let tax = energy * tax_rate;
                    let credit = day_export * feed_in_price;
                    out.usage += kwh;
                    out.energy += energy;
                    out.tax += tax;
                    out.credit += credit;
                    let e = out.by_day.entry(d).or_insert(0.0);
                    *e += energy + tax - credit;
                }
                used_before += kwh;
            } else if d >= start {
                // A day with no consumption value contributes only its export credit.
                let credit = day_export * feed_in_price;
                if credit != 0.0 {
                    out.credit += credit;
                    let e = out.by_day.entry(d).or_insert(0.0);
                    *e -= credit;
                }
            }
            d += Duration::days(1);
        }
        if c.start >= start && c.start <= end {
            out.fixed += tariff.fixed_charge;
        }
    }
    out.total = out.energy + out.tax + out.fixed - out.credit;
    Ok(out)
}

/// Distinct cycles that overlap `[start, end]`, sorted by start. Explicit billing periods win;
/// days outside any explicit period use the fixed-length cycle from the tariff anchor.
pub fn cycles_in_range(
    tariff: &Tariff,
    periods: &[BillingPeriod],
    start: NaiveDate,
    end: NaiveDate,
) -> Vec<Cycle> {
    let mut set: Vec<Cycle> = Vec::new();
    let mut d = start;
    while d <= end {
        let c = cycle_for(tariff, periods, d);
        if !set.contains(&c) {
            set.push(c);
        }
        // Jump to the end of this cycle to keep this cheap for long ranges.
        let next = c.end;
        if next <= d {
            d += Duration::days(1);
        } else {
            d = next;
        }
    }
    set.sort_by_key(|c| c.start);
    set
}

/// Sum consumption across all consumption registers of a meter for a range.
pub fn meter_usage_for_range(db: &Db, meter_id: i64, start: NaiveDate, end: NaiveDate) -> Result<f64> {
    let mut total = 0.0;
    for r in db.list_registers(meter_id)? {
        if r.enabled && r.role == RegisterRole::Consumption {
            let readings = db.list_readings(r.id)?;
            total += sum_range(&daily_series(&readings, start, end), start, end).total;
        }
    }
    Ok(total)
}
