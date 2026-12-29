//! GPX: trasa s časem (`trkpt` s `ele`, `time`, rozšíření Garminu `hr`, `cad`).
use crate::parsed::{activity_type, haversine, Parsed, Point};
use anyhow::{bail, Result};
use chrono::{DateTime, Local};
use quick_xml::{events::Event, Reader};

#[derive(Default)]
struct Raw {
    lat: f64,
    lon: f64,
    ele: Option<f64>,
    time: Option<DateTime<Local>>,
    hr: Option<f64>,
    cad: Option<f64>,
}

fn local(name: &[u8]) -> &[u8] {
    name.iter().rposition(|b| *b == b':').map(|i| &name[i + 1..]).unwrap_or(name)
}

pub fn parse(bytes: &[u8]) -> Result<Parsed> {
    let mut r = Reader::from_reader(bytes);
    r.config_mut().trim_text(true);
    let (mut pts, mut name, mut typ) = (Vec::<Raw>::new(), String::new(), String::new());
    let mut cur: Option<Raw> = None;
    let mut path: Vec<Vec<u8>> = vec![];
    let mut buf = vec![];
    loop {
        match r.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let n = local(e.name().as_ref()).to_vec();
                if n == b"trkpt" {
                    let mut p = Raw::default();
                    let mut ok = (false, false);
                    for a in e.attributes().flatten() {
                        let v: Option<f64> = std::str::from_utf8(&a.value).ok().and_then(|s| s.trim().parse().ok());
                        match (local(a.key.as_ref()), v) {
                            (b"lat", Some(v)) => (p.lat, ok.0) = (v, true),
                            (b"lon", Some(v)) => (p.lon, ok.1) = (v, true),
                            _ => {}
                        }
                    }
                    cur = (ok.0 && ok.1).then_some(p);
                }
                path.push(n);
            }
            Ok(Event::End(_)) => {
                if path.pop().as_deref() == Some(b"trkpt") {
                    if let Some(p) = cur.take() {
                        pts.push(p);
                    }
                }
            }
            Ok(Event::Text(t)) => {
                let s = String::from_utf8_lossy(t.as_ref()).trim().to_string();
                let tag = path.last().map(Vec::as_slice).unwrap_or(b"");
                let in_trk = path.iter().any(|p| p == b"trk");
                match (tag, cur.as_mut()) {
                    (b"ele", Some(p)) => p.ele = s.parse().ok(),
                    (b"time", Some(p)) => p.time = DateTime::parse_from_rfc3339(&s).ok().map(|d| d.with_timezone(&Local)),
                    (b"hr", Some(p)) => p.hr = s.parse().ok(),
                    (b"cad", Some(p)) => p.cad = s.parse().ok(),
                    (b"name", None) if in_trk && name.is_empty() => name = s,
                    (b"type", None) if in_trk => typ = s,
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => bail!(peaka_core::trf!("GPX nejde přečíst: {e}")),
            _ => {}
        }
        buf.clear();
    }
    let pts: Vec<Raw> = pts.into_iter().filter(|p| p.time.is_some()).collect();
    if pts.len() < 2 {
        bail!(peaka_core::tr!("GPX nemá trasu s časem (aspoň dva body trkpt s <time>)"));
    }
    let t0 = pts[0].time.unwrap();
    let mut dist = 0.0;
    let mut out: Vec<Point> = Vec::with_capacity(pts.len());
    for (i, p) in pts.iter().enumerate() {
        let t = (p.time.unwrap() - t0).num_milliseconds() as f64 / 1000.0;
        let mut speed = None;
        if i > 0 {
            let q = &pts[i - 1];
            let d = haversine((q.lat, q.lon), (p.lat, p.lon));
            dist += d;
            let dt = t - out[i - 1].t;
            speed = (dt > 0.0).then_some(d / dt);
        }
        out.push(Point { t, hr: p.hr, speed, ele: p.ele, cad: p.cad, dist: Some(dist), lat: Some(p.lat), lon: Some(p.lon) });
    }
    let typ = activity_type(&typ, "").to_string();
    let mut parsed = Parsed {
        start: t0.naive_local(),
        name: if name.is_empty() { "Trasa z GPX".into() } else { name.chars().take(120).collect() },
        typ: if typ == "other" { "running".into() } else { typ },
        distance_m: None,
        duration_s: None,
        avg_hr: None,
        max_hr: None,
        elevation_m: None,
        kcal: None,
        points: out,
        laps: vec![],
    };
    parsed.fill_from_points();
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GPX: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<gpx version="1.1" creator="test" xmlns="http://www.topografix.com/GPX/1/1" xmlns:gpxtpx="http://www.garmin.com/xmlschemas/TrackPointExtension/v1">
  <metadata><name>metadata se nebere</name></metadata>
  <trk><name>Syntetický běh</name><type>running</type><trkseg>
    <trkpt lat="50.0000" lon="14.0000"><ele>200</ele><time>2026-06-01T06:00:00Z</time>
      <extensions><gpxtpx:TrackPointExtension><gpxtpx:hr>120</gpxtpx:hr><gpxtpx:cad>80</gpxtpx:cad></gpxtpx:TrackPointExtension></extensions></trkpt>
    <trkpt lat="50.0050" lon="14.0000"><ele>210</ele><time>2026-06-01T06:03:00Z</time>
      <extensions><gpxtpx:TrackPointExtension><gpxtpx:hr>140</gpxtpx:hr></gpxtpx:TrackPointExtension></extensions></trkpt>
    <trkpt lat="50.0100" lon="14.0000"><ele>205</ele><time>2026-06-01T06:06:00Z</time></trkpt>
    <trkpt lat="bad" lon="14.0"><time>2026-06-01T06:07:00Z</time></trkpt>
  </trkseg></trk>
</gpx>"#;

    #[test]
    fn trasa_z_gpx() {
        let p = parse(GPX.as_bytes()).unwrap();
        assert_eq!(p.name, "Syntetický běh");
        assert_eq!(p.typ, "running");
        assert_eq!(p.points.len(), 3, "bod se špatnou souřadnicí se vynechá");
        assert_eq!(p.duration_s, Some(360.0));
        assert!((p.distance_m.unwrap() - 1112.0).abs() < 3.0, "{:?}", p.distance_m);
        assert_eq!((p.avg_hr, p.max_hr, p.elevation_m), (Some(130.0), Some(140.0), Some(10.0)));
        assert_eq!(p.points[0].cad, Some(80.0));
        let expected = DateTime::parse_from_rfc3339("2026-06-01T06:00:00Z").unwrap().with_timezone(&Local).naive_local();
        assert_eq!(p.start, expected);
        assert!(parse(b"<gpx><trk><trkseg><trkpt lat=\"1\" lon=\"2\"/></trkseg></trk></gpx>").is_err());
        assert!(parse(b"nesmysl <<<").is_err());
    }
}
