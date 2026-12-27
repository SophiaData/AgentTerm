use chrono::{Datelike, Local, NaiveTime, TimeZone};

use super::*;

pub(crate) fn validate_schedule(schedule: &ScheduleSpec) -> Result<(), String> {
    match schedule {
        ScheduleSpec::Interval { minutes }
            if !(MIN_INTERVAL_MINUTES..=MAX_INTERVAL_MINUTES).contains(minutes) =>
        {
            Err("运行间隔需在 1 分钟到 7 天之间".into())
        }
        ScheduleSpec::Daily { hour, minute } if *hour > 23 || *minute > 59 => {
            Err("每天执行时间无效".into())
        }
        ScheduleSpec::Cron { expression } => validate_cron(expression),
        ScheduleSpec::GitEvent { event } => clean_token(event, "事件名", 120).map(|_| ()),
        _ => Ok(()),
    }
}

pub(crate) fn effective_schedule(task: &ScheduledTask) -> ScheduleSpec {
    task.schedule.clone().unwrap_or(ScheduleSpec::Interval {
        minutes: task
            .interval_minutes
            .clamp(MIN_INTERVAL_MINUTES, MAX_INTERVAL_MINUTES),
    })
}

pub(crate) fn next_run(schedule: &ScheduleSpec, now: u64) -> Result<u64, String> {
    match schedule {
        ScheduleSpec::Interval { minutes } => {
            Ok(now.saturating_add(minutes.saturating_mul(60_000)))
        }
        ScheduleSpec::Daily { hour, minute } => next_daily(now, *hour, *minute),
        ScheduleSpec::Cron { expression } => next_cron(now, expression),
        ScheduleSpec::GitEvent { .. } => Ok(u64::MAX),
    }
}

pub(crate) fn validate_cron(expression: &str) -> Result<(), String> {
    parse_cron(expression).map(|_| ())
}

pub(crate) fn next_cron(now: u64, expression: &str) -> Result<u64, String> {
    let schedule = parse_cron(expression)?;
    let now_local = Local
        .timestamp_millis_opt(now as i64)
        .earliest()
        .ok_or_else(|| "无法读取 Cron 当前时间".to_string())?;
    let mut date = now_local.date_naive();
    for _ in 0..=(8 * 366) {
        if schedule.matches_date(date) {
            for hour in 0..24 {
                if !schedule.hour.values[hour] {
                    continue;
                }
                for (minute, enabled) in schedule.minute.values.iter().enumerate().take(60) {
                    if !enabled {
                        continue;
                    }
                    let time = NaiveTime::from_hms_opt(hour as u32, minute as u32, 0)
                        .ok_or_else(|| "无法计算 Cron 下一次执行时间".to_string())?;
                    if let Some(candidate) = Local
                        .from_local_datetime(&date.and_time(time))
                        .earliest()
                        .map(|value| value.timestamp_millis())
                        .filter(|value| *value > now as i64)
                    {
                        return u64::try_from(candidate)
                            .map_err(|_| "无法计算 Cron 下一次执行时间".to_string());
                    }
                }
            }
        }
        date = date
            .succ_opt()
            .ok_or_else(|| "无法计算 Cron 下一次执行时间".to_string())?;
    }
    Err("Cron 在八年内没有可执行时间".into())
}

#[derive(Debug)]
pub(crate) struct CronSchedule {
    minute: CronField,
    hour: CronField,
    day_of_month: CronField,
    month: CronField,
    day_of_week: CronField,
}

impl CronSchedule {
    fn matches_date(&self, date: chrono::NaiveDate) -> bool {
        let month = self.month.values[date.month() as usize];
        let day = self.day_of_month.values[date.day() as usize];
        let weekday = self.day_of_week.values[date.weekday().num_days_from_sunday() as usize];
        let date_matches = match (self.day_of_month.wildcard, self.day_of_week.wildcard) {
            (true, true) => true,
            (true, false) => weekday,
            (false, true) => day,
            (false, false) => day || weekday,
        };
        month && date_matches
    }
}

#[derive(Debug)]
pub(crate) struct CronField {
    values: Vec<bool>,
    wildcard: bool,
}

pub(crate) fn parse_cron(expression: &str) -> Result<CronSchedule, String> {
    if expression.len() > 120 {
        return Err("Cron 表达式过长".into());
    }
    let fields = expression.split_whitespace().collect::<Vec<_>>();
    if fields.len() != 5 {
        return Err("Cron 必须包含分钟、小时、日期、月份、星期五段".into());
    }
    Ok(CronSchedule {
        minute: parse_cron_field(fields[0], 0, 59, false, "分钟")?,
        hour: parse_cron_field(fields[1], 0, 23, false, "小时")?,
        day_of_month: parse_cron_field(fields[2], 1, 31, false, "日期")?,
        month: parse_cron_field(fields[3], 1, 12, false, "月份")?,
        day_of_week: parse_cron_field(fields[4], 0, 7, true, "星期")?,
    })
}

pub(crate) fn parse_cron_field(
    expression: &str,
    minimum: u32,
    maximum: u32,
    sunday_is_seven: bool,
    label: &str,
) -> Result<CronField, String> {
    let mut values = vec![false; maximum as usize + 1];
    let wildcard = expression == "*";
    for item in expression.split(',') {
        if item.is_empty() {
            return Err(format!("Cron {label}段包含空项"));
        }
        let (base, step) = match item.split_once('/') {
            Some((base, raw_step)) => {
                if raw_step.is_empty() || raw_step.contains('/') {
                    return Err(format!("Cron {label}段步长无效"));
                }
                let step = raw_step
                    .parse::<u32>()
                    .ok()
                    .filter(|step| *step > 0)
                    .ok_or_else(|| format!("Cron {label}段步长必须为正整数"))?;
                (base, Some(step))
            }
            None => (item, None),
        };
        let (start, end) = if base == "*" {
            (minimum, maximum)
        } else if let Some((start, end)) = base.split_once('-') {
            if end.contains('-') {
                return Err(format!("Cron {label}段范围语法无效"));
            }
            let start = parse_cron_number(start, minimum, maximum, label)?;
            let end = parse_cron_number(end, minimum, maximum, label)?;
            if start > end {
                return Err(format!("Cron {label}段范围起点不能大于终点"));
            }
            (start, end)
        } else {
            let value = parse_cron_number(base, minimum, maximum, label)?;
            (value, if step.is_some() { maximum } else { value })
        };
        let step = step.unwrap_or(1);
        for value in (start..=end).step_by(step as usize) {
            values[normalize_cron_value(value, sunday_is_seven) as usize] = true;
        }
    }
    Ok(CronField { values, wildcard })
}

pub(crate) fn parse_cron_number(
    value: &str,
    minimum: u32,
    maximum: u32,
    label: &str,
) -> Result<u32, String> {
    let value = value
        .parse::<u32>()
        .map_err(|_| format!("Cron {label}段必须是数字"))?;
    if !(minimum..=maximum).contains(&value) {
        return Err(format!("Cron {label}段必须在 {minimum} 到 {maximum} 之间"));
    }
    Ok(value)
}

pub(crate) fn normalize_cron_value(value: u32, sunday_is_seven: bool) -> u32 {
    if sunday_is_seven && value == 7 {
        0
    } else {
        value
    }
}

pub(crate) fn next_daily(now_ms: u64, hour: u8, minute: u8) -> Result<u64, String> {
    next_daily_in(Local, now_ms, hour, minute)
}

pub(crate) fn next_daily_in<Tz: TimeZone>(
    timezone: Tz,
    now_ms: u64,
    hour: u8,
    minute: u8,
) -> Result<u64, String> {
    let time = NaiveTime::from_hms_opt(u32::from(hour), u32::from(minute), 0)
        .ok_or_else(|| "每天执行时间无效".to_string())?;
    let now = timezone
        .timestamp_millis_opt(now_ms as i64)
        .earliest()
        .ok_or_else(|| "无法读取本地时间".to_string())?;
    let mut date = now.date_naive();
    for _ in 0..370 {
        // Choose the first occurrence before comparing with now, so a clock
        // that repeats during fall-back cannot schedule the same day twice.
        let candidate = timezone
            .from_local_datetime(&date.and_time(time))
            .earliest()
            .and_then(|value| u64::try_from(value.timestamp_millis()).ok());
        if let Some(candidate_ms) = candidate.filter(|value| *value > now_ms) {
            return Ok(candidate_ms);
        }
        date = date
            .succ_opt()
            .ok_or_else(|| "无法计算下一次执行时间".to_string())?;
    }
    Err("无法计算下一次执行时间".into())
}

pub(crate) fn clean_text(value: &str, label: &str, limit: usize) -> Result<String, String> {
    let text = value.trim().replace("\r\n", "\n").replace('\r', "\n");
    if text.is_empty() {
        return Err(format!("{label}不能为空"));
    }
    if text.chars().count() > limit
        || text
            .chars()
            .any(|ch| ch.is_control() && ch != '\n' && ch != '\t')
    {
        return Err(format!("{label}包含无效字符或超过 {limit} 个字符"));
    }
    Ok(text)
}

pub(crate) fn clean_token(value: &str, label: &str, limit: usize) -> Result<String, String> {
    if value.chars().count() > limit
        || value
            .chars()
            .any(|ch| !(ch.is_ascii_alphanumeric() || "._:/@+-".contains(ch)))
    {
        return Err(format!(
            "{label}只能包含字母、数字和 . _ : / @ + -，且最多 {limit} 个字符"
        ));
    }
    Ok(value.to_string())
}

pub(crate) fn unique_id(tasks: &[ScheduledTask]) -> String {
    let millis = now_ms();
    let mut sequence = 0u32;
    loop {
        let id = format!("task-{millis}-{sequence}");
        if tasks.iter().all(|task| task.id != id) {
            return id;
        }
        sequence += 1;
    }
}
