//! The kind `mc` of evidence record (16.3): the file `evidence/samples.csv` and the statistics of
//! `metrics`, computed from it alike everywhere.

/// Where `samples.csv` is in a record.
pub const SAMPLES: &str = "evidence/samples.csv";

/// The content of `samples.csv`: the metric ids of its columns, and for each sample its
/// number and the value of each metric, `None` when the sample did not give it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Samples {
    pub metrics: Vec<String>,
    pub rows: Vec<(i64, Vec<Option<f64>>)>,
}

/// A number as `samples.csv` writes it (16.3): a floating-point number of rule 9 of 3.2.3, the
/// shortest that reads back as the same number, so `1.0e-9`, never `1e-9`.
pub fn number_text(x: f64) -> String {
    toa_core::manifest::float_text(x)
}

impl Samples {
    /// The text of the file: UTF-8, lines ending in LF.
    pub fn text(&self) -> String {
        let mut s = String::from("sample");
        for m in &self.metrics {
            s.push(',');
            s.push_str(m);
        }
        s.push('\n');
        for (k, vals) in &self.rows {
            s.push_str(&k.to_string());
            for v in vals {
                s.push(',');
                if let Some(x) = v {
                    s.push_str(&number_text(*x));
                }
            }
            s.push('\n');
        }
        s
    }

    /// Read the file; `Err` says what is wrong with it.
    pub fn parse(bytes: &[u8]) -> Result<Samples, String> {
        let text = std::str::from_utf8(bytes).map_err(|_| "it is not UTF-8".to_string())?;
        if text.contains('\r') {
            return Err("its lines end in CR LF; they end in LF".into());
        }
        if !text.ends_with('\n') {
            return Err("its last line does not end in LF".into());
        }
        let mut lines = text[..text.len() - 1].split('\n');
        let head = lines.next().unwrap_or("");
        let mut cols = head.split(',');
        if cols.next() != Some("sample") {
            return Err("its first line starts with sample".into());
        }
        let metrics: Vec<String> = cols.map(str::to_string).collect();
        if metrics.is_empty() || metrics.iter().any(|m| !crate::tbn::is_id(m)) {
            return Err("the first line holds sample and the metric ids".into());
        }
        if metrics.iter().enumerate().any(|(i, m)| metrics[..i].contains(m)) {
            return Err("a metric is a column twice".into());
        }
        let mut rows = Vec::new();
        for (i, l) in lines.enumerate() {
            let line = i + 2;
            let mut cells = l.split(',');
            let ks = cells.next().unwrap_or("");
            let k: i64 = ks
                .parse()
                .ok()
                .filter(|k: &i64| *k >= 1 && k.to_string() == ks)
                .ok_or(format!("line {line}: the number of a sample, 1 or more, comes first"))?;
            let vals: Vec<&str> = cells.collect();
            if vals.len() != metrics.len() {
                return Err(format!("line {line}: {} values, for {} metrics", vals.len(), metrics.len()));
            }
            let mut row = Vec::with_capacity(vals.len());
            for v in vals {
                if v.is_empty() {
                    row.push(None);
                    continue;
                }
                // an integer or a floating-point number as in rule 9 of 3.2.3, never .inf or .nan
                match toa_core::manifest::plain_value(v) {
                    Ok(toa_core::manifest::Value::Int(i)) => row.push(Some(i as f64)),
                    Ok(toa_core::manifest::Value::Float(x)) if x.is_finite() => row.push(Some(x)),
                    _ => return Err(format!("line {line}: {v:?} is not a number as 3.2.3 writes one (rule 9)")),
                }
            }
            rows.push((k, row));
        }
        Ok(Samples { metrics, rows })
    }

    /// The values of one column.
    pub fn column(&self, metric: &str) -> Option<Vec<Option<f64>>> {
        let i = self.metrics.iter().position(|m| m == metric)?;
        Some(self.rows.iter().map(|(_, r)| r[i]).collect())
    }
}

/// `samples.csv` of a record (16.3): read, with one line for each sample from `first` to `last`
/// in order, and the columns the metrics in order. The range is compared, never laid out
/// (chapter 11). `Err` says what is wrong.
pub fn check_samples(bytes: &[u8], metrics: Option<&[String]>, first: i64, last: i64) -> Result<Samples, String> {
    let s = Samples::parse(bytes)?;
    if let Some(ids) = metrics {
        if ids != s.metrics.as_slice() {
            return Err(format!("the columns are sample and the testbench's metrics in order: {}", ids.join(", ")));
        }
    }
    let in_order = s
        .rows
        .iter()
        .enumerate()
        .all(|(i, (k, _))| i64::try_from(i).ok().and_then(|i| first.checked_add(i)) == Some(*k));
    let count_ok = last.checked_sub(first).and_then(|d| d.checked_add(1)).and_then(|n| u64::try_from(n).ok())
        == Some(s.rows.len() as u64);
    if !(in_order && count_ok) {
        return Err(format!("one line for each sample from {first} to {last}, in order"));
    }
    // samples whose statistics overflow at some step can be written as no record (16.3)
    for m in &s.metrics {
        if let Some(col) = s.column(m) {
            stats(&col).map_err(|why| format!("{m}: {why}"))?;
        }
    }
    Ok(s)
}

/// The statistics of a metric over the samples (`evd`, the kind `mc`).
#[derive(Debug, Clone, PartialEq)]
pub struct Stats {
    pub n: u64,
    pub failed: u64,
    pub mean: Option<f64>,
    /// The standard deviation with `n − 1` as divisor; when `n` is 2 or more.
    pub sigma: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

/// The statistics of the values of a column, by the one algorithm of 16.3: the mean as the sum
/// in the order of the samples divided by `n`, sigma from the sum, in that order, of the squared
/// differences from the mean, divided by `n − 1`. Each step is one binary64 operation rounded to
/// the nearest, ties to even, never fused with another (Rust's `f64` does so: it contracts no
/// multiplication and addition by itself). A step that overflows ends it: `Err`, and such
/// samples are written as no record (16.3).
pub fn stats(values: &[Option<f64>]) -> Result<Stats, String> {
    let xs: Vec<f64> = values.iter().flatten().copied().collect();
    let n = xs.len() as u64;
    let failed = values.len() as u64 - n;
    if xs.is_empty() {
        return Ok(Stats { n, failed, mean: None, sigma: None, min: None, max: None });
    }
    let finite = |x: f64, what: &str| if x.is_finite() { Ok(x) } else { Err(format!("{what} overflows (16.3)")) };
    let mut sum = 0.0f64;
    for x in &xs {
        sum = finite(sum + x, "the sum of the values")?;
    }
    let mean = finite(sum / xs.len() as f64, "the mean")?;
    let sigma = if xs.len() >= 2 {
        let mut squares = 0.0f64;
        for x in &xs {
            let d = finite(x - mean, "a difference from the mean")?;
            let sq = finite(d * d, "the square of a difference from the mean")?;
            squares = finite(squares + sq, "the sum of the squares")?;
        }
        Some(finite((squares / (xs.len() - 1) as f64).sqrt(), "sigma")?)
    } else {
        None
    };
    let min = xs.iter().copied().fold(f64::INFINITY, f64::min);
    let max = xs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let unsigned_zero = |x| if x == 0.0 { 0.0 } else { x };
    Ok(Stats {
        n,
        failed,
        mean: Some(unsigned_zero(mean)),
        sigma: sigma.map(unsigned_zero),
        min: Some(unsigned_zero(min)),
        max: Some(unsigned_zero(max)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_read_back() {
        let s = Samples {
            metrics: vec!["x".into(), "y".into()],
            rows: vec![
                (1, vec![Some(4.767109420596355e-11), None]),
                (2, vec![None, None]),
                (3, vec![Some(-0.1), Some(1.0)]),
            ],
        };
        let t = s.text();
        assert_eq!(t, "sample,x,y\n1,4.767109420596355e-11,\n2,,\n3,-0.1,1.0\n");
        assert_eq!(Samples::parse(t.as_bytes()).unwrap(), s);
        for bad in [
            "sample,x\r\n1,2\r\n",
            "sample,x\n1,2",
            "samples,x\n1,2\n",
            "sample,x.y\n1,2\n",
            "sample,x\n0,2\n",
            "sample,x\n1,2,3\n",
            "sample,x\n1,inf\n",
            "sample,x\n1,0x10\n",
        ] {
            assert!(Samples::parse(bad.as_bytes()).is_err(), "{bad:?}");
        }
    }

    /// Numbers as rule 9 of 3.2.3 writes them, so that what is written reads back (review 8, M28):
    /// never `1e-9`, which the table reads as no number.
    #[test]
    fn numbers_as_rule_9_writes_them() {
        for (x, t) in [
            (1e-9, "1.0e-9"),
            (2.0, "2.0"),
            (-0.5, "-0.5"),
            (1.5e300, "1.5e+300"),
            (1e16, "1.0e+16"),
            (f64::MAX, "1.7976931348623157e+308"),
            (5e-324, "5.0e-324"),
            (-0.0, "-0.0"),
            (0.1 + 0.2, "0.30000000000000004"),
        ] {
            assert_eq!(number_text(x), t);
            let read = toa_core::manifest::parse(format!("x: {t}\n").as_bytes()).unwrap();
            assert_eq!(read.get("x").unwrap().value, toa_core::manifest::Value::Float(x), "{t}");
        }
        let s = Samples { metrics: vec!["x".into()], rows: vec![(1, vec![Some(1e-9)])] };
        assert_eq!(s.text(), "sample,x\n1,1.0e-9\n");
        assert_eq!(Samples::parse(s.text().as_bytes()).unwrap(), s);
    }

    #[test]
    fn the_statistics() {
        let s = stats(&[Some(1.0), None, Some(3.0), Some(2.0)]).unwrap();
        assert_eq!(s, Stats { n: 3, failed: 1, mean: Some(2.0), sigma: Some(1.0), min: Some(1.0), max: Some(3.0) });
        let one = stats(&[Some(0.5)]).unwrap();
        assert_eq!((one.n, one.sigma, one.mean), (1, None, Some(0.5)));
        let none = stats(&[None, None]).unwrap();
        assert_eq!((none.n, none.failed, none.mean), (0, 2, None));
        // a decision: the mean is the fraction of samples that gave 1
        assert_eq!(stats(&[Some(1.0), Some(0.0), Some(1.0), Some(1.0)]).unwrap().mean, Some(0.75));
    }

    /// A step that overflows ends the statistics (16.3), though the mean could be written.
    #[test]
    fn an_overflow_at_any_step() {
        assert!(stats(&[Some(1.0e308), Some(1.0e308)]).is_err(), "the sum");
        assert!(stats(&[Some(1.0e200), Some(-1.0e200)]).is_err(), "a square");
        assert!(stats(&[Some(1.0e153), Some(-1.0e153)]).is_ok());
        assert!(check_samples(b"sample,x\n1,1.0e+308\n2,1.0e+308\n", None, 1, 2).is_err());
    }
}
