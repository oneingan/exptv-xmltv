use chrono::{DateTime, Datelike, Duration, TimeZone, Timelike, Utc};

use crate::exptv;

const CHANNEL_ID: &str = "exptv";

#[derive(Debug, Clone)]
struct Segment {
    start: DateTime<Utc>,
    stop: DateTime<Utc>,
    key: String,
    file: Option<String>,
}

#[derive(Debug, Clone)]
struct Programme {
    start: DateTime<Utc>,
    stop: DateTime<Utc>,
    key: String,
    file: Option<String>,
}

pub fn render_xmltv(
    week: &exptv::WeekSchedule,
    now: DateTime<Utc>,
    horizon_days: i64,
    base_url: &str,
    time_offset_secs: i64,
) -> String {
    let base_url = base_url.trim_end_matches('/');

    // Shift programme timestamps by `time_offset_secs` (positive moves times forward).
    // Internally we generate the schedule on a shifted timeline so the output still
    // covers [now, now + horizon].
    let offset = Duration::seconds(time_offset_secs);
    let now = now - offset;

    let start_of_today = Utc
        .with_ymd_and_hms(now.year(), now.month(), now.day(), 0, 0, 0)
        .single()
        .unwrap_or(now);

    // Generate a bit of history so programmes that started before midnight (UTC)
    // and overlap `now` keep their real start time.
    let start_gen = start_of_today - Duration::days(1);

    // Rolling horizon from `now`.
    let end_cut = now + Duration::days(horizon_days);

    // Generate extra time so the last programme gets a proper stop timestamp.
    let end_gen = end_cut + Duration::days(1);

    let segments = build_segments(week, start_gen, end_gen);
    let programmes = merge_segments(segments)
        .into_iter()
        .filter(|p| p.stop > now && p.start < end_cut)
        .collect::<Vec<_>>();
    let meta = build_meta(week, base_url);
    render_xml(meta, programmes, week, offset)
}

fn build_meta(_week: &exptv::WeekSchedule, base_url: &str) -> XmlMeta {
    XmlMeta {
        channel_id: CHANNEL_ID.to_string(),
        channel_name: "EXP TV".to_string(),
        channel_icon: Some(format!("{base_url}/logo.jpg")),
        channel_url: Some(format!("{base_url}/")),
        generator_name: "exptv-xmltv".to_string(),
        content_base_url: format!("{base_url}/content2/"),
    }
}

fn build_segments(
    week: &exptv::WeekSchedule,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
) -> Vec<Segment> {
    let mut out = Vec::new();
    let mut t = start;

    while t < end {
        let stop = t + Duration::minutes(30);
        let wd = t.weekday();
        let day = week.days.get(&wd);
        let hour = t.hour() as usize;
        let half = if t.minute() < 30 { 0 } else { 1 };

        let key = day
            .and_then(|d| slot_key(week, d, hour, half))
            .unwrap_or_else(|| "UNKNOWN".to_string());

        let file = week
            .contents
            .get(&key)
            .map(|i| i.file.clone())
            .filter(|f| !f.trim().is_empty());

        out.push(Segment {
            start: t,
            stop,
            key: key.clone(),
            file,
        });

        t = stop;
    }

    out
}

fn slot_key(
    _week: &exptv::WeekSchedule,
    day: &exptv::DaySchedule,
    hour: usize,
    half: i32,
) -> Option<String> {
    let b1 = day.b1.get(hour).and_then(|v| v.clone());
    let b2 = day.b2.get(hour).and_then(|v| v.clone());

    if half == 0 {
        return b1;
    }

    match b2 {
        None => b1,
        Some(k) => Some(k),
    }
}

fn merge_segments(segments: Vec<Segment>) -> Vec<Programme> {
    let mut out: Vec<Programme> = Vec::new();
    for seg in segments {
        if let Some(last) = out.last_mut() {
            let should_merge = if last.stop != seg.start {
                false
            } else if last.file.is_some() && last.file == seg.file {
                true
            } else {
                last.file.is_none() && seg.file.is_none() && last.key == seg.key
            };

            if should_merge {
                last.stop = seg.stop;
                continue;
            }
        }
        out.push(Programme {
            start: seg.start,
            stop: seg.stop,
            key: seg.key,
            file: seg.file,
        });
    }
    out
}

#[derive(Debug, Clone)]
struct XmlMeta {
    channel_id: String,
    channel_name: String,
    channel_icon: Option<String>,
    channel_url: Option<String>,
    generator_name: String,
    content_base_url: String,
}

fn render_xml(
    meta: XmlMeta,
    programmes: Vec<Programme>,
    week: &exptv::WeekSchedule,
    offset: Duration,
) -> String {
    let mut xml = String::new();
    xml.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    xml.push_str(&format!(
        "<tv generator-info-name=\"{}\">\n",
        xml_escape(&meta.generator_name)
    ));

    xml.push_str(&format!("  <channel id=\"{}\">\n", xml_escape(&meta.channel_id)));
    xml.push_str(&format!(
        "    <display-name lang=\"en\">{}</display-name>\n",
        xml_escape(&meta.channel_name)
    ));
    if let Some(icon) = &meta.channel_icon {
        xml.push_str(&format!(
            "    <icon src=\"{}\" />\n",
            xml_escape(icon)
        ));
    }
    if let Some(url) = &meta.channel_url {
        xml.push_str(&format!("    <url>{}</url>\n", xml_escape(url)));
    }
    xml.push_str("  </channel>\n");

    let mut prev_title: Option<String> = None;
    let mut prev_desc: Option<String> = None;
    let mut prev_stop: Option<DateTime<Utc>> = None;

    for p in programmes {
        let (mut title, mut desc) = resolve_programme(week, &p.key);
        if title == "CONTINUED" {
            if prev_stop == Some(p.start) {
                if let Some(pt) = &prev_title {
                    title = pt.clone();
                }
                if let Some(pd) = &prev_desc {
                    if !pd.trim().is_empty() {
                        desc = pd.clone();
                    }
                }
            }
        }

        let start = (p.start + offset).format("%Y%m%d%H%M%S %z").to_string();
        let stop = (p.stop + offset).format("%Y%m%d%H%M%S %z").to_string();

        xml.push_str(&format!(
            "  <programme start=\"{}\" stop=\"{}\" channel=\"{}\">\n",
            start,
            stop,
            xml_escape(&meta.channel_id)
        ));
        xml.push_str(&format!(
            "    <title lang=\"en\">{}</title>\n",
            xml_escape(&title)
        ));
        if !desc.is_empty() {
            xml.push_str(&format!(
                "    <desc lang=\"en\">{}</desc>\n",
                xml_escape(&desc)
            ));
        }

        if let Some(file) = &p.file {
            let stream_url = format!("{}{}", meta.content_base_url, file);
            xml.push_str(&format!(
                "    <url system=\"exptv-content2\">{}</url>\n",
                xml_escape(&stream_url)
            ));
        }
        xml.push_str("  </programme>\n");

        prev_title = Some(title);
        prev_desc = Some(desc);
        prev_stop = Some(p.stop);
    }

    xml.push_str("</tv>\n");
    xml
}

fn resolve_programme(week: &exptv::WeekSchedule, key: &str) -> (String, String) {
    match week.contents.get(key) {
        Some(item) => {
            if item.title.trim() == "\u{2193}" {
                // Should usually be merged away; keep a usable fallback.
                ("CONTINUED".to_string(), item.description.clone())
            } else {
                (item.title.clone(), item.description.clone())
            }
        }
        None => (key.to_string(), String::new()),
    }
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}
