//! Differential tests: every generated pattern type and set type against
//! the pinned `regex` release.

use tachyscan_fixture_diff::{Caps, Case, Dyn, DynSet, Span};

macro_rules! shards {
    ($($s:ident),*) => {
        static SHARDS: &[(&[Case], &[(&str, &str, &str)], &[(&str, &str, bool, bool)])] = &[$(($s::CASES, $s::REJECTED, $s::MUST_FAIL)),*];
    };
}
shards!(
    tachyscan_fixture_diff_s0,
    tachyscan_fixture_diff_s1,
    tachyscan_fixture_diff_s2,
    tachyscan_fixture_diff_s3,
    tachyscan_fixture_diff_s4,
    tachyscan_fixture_diff_s5,
    tachyscan_fixture_diff_s6,
    tachyscan_fixture_diff_s7
);

enum Upstream {
    Text(regex::Regex),
    Bytes(regex::bytes::Regex),
}

enum UpstreamSet {
    Text(regex::RegexSet),
    Bytes(regex::bytes::RegexSet),
}

struct Oracle {
    up: Upstream,
    sets: [UpstreamSet; 2],
}

fn oracle(c: &Case) -> Oracle {
    let up = if c.bytes {
        Upstream::Bytes(
            regex::bytes::RegexBuilder::new(c.pattern)
                .case_insensitive(c.case_insensitive)
                .unicode(c.unicode)
                .line_terminator(c.line_terminator)
                .build()
                .unwrap(),
        )
    } else {
        Upstream::Text(
            regex::RegexBuilder::new(c.pattern)
                .case_insensitive(c.case_insensitive)
                .unicode(c.unicode)
                .line_terminator(c.line_terminator)
                .build()
                .unwrap(),
        )
    };
    let set = |pats: &[&str]| {
        if c.bytes {
            UpstreamSet::Bytes(
                regex::bytes::RegexSetBuilder::new(pats)
                    .case_insensitive(c.case_insensitive)
                    .unicode(c.unicode)
                    .line_terminator(c.line_terminator)
                    .build()
                    .unwrap(),
            )
        } else {
            UpstreamSet::Text(
                regex::RegexSetBuilder::new(pats)
                    .case_insensitive(c.case_insensitive)
                    .unicode(c.unicode)
                    .line_terminator(c.line_terminator)
                    .build()
                    .unwrap(),
            )
        }
    };
    let sets = [set(&[c.pattern]), set(&["[ab]", c.pattern])];
    Oracle { up, sets }
}

impl Oracle {
    fn is_match_at(&self, h: &[u8], s: usize) -> bool {
        match &self.up {
            Upstream::Text(r) => r.is_match_at(std::str::from_utf8(h).unwrap(), s),
            Upstream::Bytes(r) => r.is_match_at(h, s),
        }
    }
    fn find_at(&self, h: &[u8], s: usize) -> Option<Span> {
        match &self.up {
            Upstream::Text(r) => r
                .find_at(std::str::from_utf8(h).unwrap(), s)
                .map(|m| (m.start(), m.end())),
            Upstream::Bytes(r) => r.find_at(h, s).map(|m| (m.start(), m.end())),
        }
    }
    fn captures_at(&self, h: &[u8], s: usize) -> Option<Caps> {
        match &self.up {
            Upstream::Text(r) => r
                .captures_at(std::str::from_utf8(h).unwrap(), s)
                .map(|c| c.iter().map(|g| g.map(|m| (m.start(), m.end()))).collect()),
            Upstream::Bytes(r) => r
                .captures_at(h, s)
                .map(|c| c.iter().map(|g| g.map(|m| (m.start(), m.end()))).collect()),
        }
    }
    fn find_iter(&self, h: &[u8]) -> Vec<Span> {
        match &self.up {
            Upstream::Text(r) => r
                .find_iter(std::str::from_utf8(h).unwrap())
                .map(|m| (m.start(), m.end()))
                .collect(),
            Upstream::Bytes(r) => r.find_iter(h).map(|m| (m.start(), m.end())).collect(),
        }
    }
    fn captures_iter(&self, h: &[u8]) -> Vec<Caps> {
        match &self.up {
            Upstream::Text(r) => r
                .captures_iter(std::str::from_utf8(h).unwrap())
                .map(|c| c.iter().map(|g| g.map(|m| (m.start(), m.end()))).collect())
                .collect(),
            Upstream::Bytes(r) => r
                .captures_iter(h)
                .map(|c| c.iter().map(|g| g.map(|m| (m.start(), m.end()))).collect())
                .collect(),
        }
    }
    fn split(&self, h: &[u8]) -> Vec<Vec<u8>> {
        match &self.up {
            Upstream::Text(r) => r
                .split(std::str::from_utf8(h).unwrap())
                .map(|s| s.as_bytes().to_vec())
                .collect(),
            Upstream::Bytes(r) => r.split(h).map(<[u8]>::to_vec).collect(),
        }
    }
    fn splitn(&self, h: &[u8], n: usize) -> Vec<Vec<u8>> {
        match &self.up {
            Upstream::Text(r) => r
                .splitn(std::str::from_utf8(h).unwrap(), n)
                .map(|s| s.as_bytes().to_vec())
                .collect(),
            Upstream::Bytes(r) => r.splitn(h, n).map(<[u8]>::to_vec).collect(),
        }
    }
    fn replacen(&self, h: &[u8], n: usize, rep: &str) -> Vec<u8> {
        match &self.up {
            Upstream::Text(r) => r
                .replacen(std::str::from_utf8(h).unwrap(), n, regex::NoExpand(rep))
                .as_bytes()
                .to_vec(),
            Upstream::Bytes(r) => r
                .replacen(h, n, regex::bytes::NoExpand(rep.as_bytes()))
                .to_vec(),
        }
    }
    /// Replaces each match with the spans of the groups in `held`.
    fn replace_callback(&self, h: &[u8], held: &[usize]) -> Vec<u8> {
        let render = |caps: Caps| format!("<{:?}>", pick(&caps, held));
        match &self.up {
            Upstream::Text(r) => r
                .replace_all(
                    std::str::from_utf8(h).unwrap(),
                    |c: &regex::Captures<'_>| {
                        render(c.iter().map(|g| g.map(|m| (m.start(), m.end()))).collect())
                    },
                )
                .as_bytes()
                .to_vec(),
            Upstream::Bytes(r) => r
                .replace_all(h, |c: &regex::bytes::Captures<'_>| {
                    render(c.iter().map(|g| g.map(|m| (m.start(), m.end()))).collect()).into_bytes()
                })
                .to_vec(),
        }
    }
    fn set_is_match_at(&self, i: usize, h: &[u8], s: usize) -> bool {
        match &self.sets[i] {
            UpstreamSet::Text(r) => r.is_match_at(std::str::from_utf8(h).unwrap(), s),
            UpstreamSet::Bytes(r) => r.is_match_at(h, s),
        }
    }
    fn set_matches_at(&self, i: usize, h: &[u8], s: usize) -> Vec<usize> {
        match &self.sets[i] {
            UpstreamSet::Text(r) => r
                .matches_at(std::str::from_utf8(h).unwrap(), s)
                .into_iter()
                .collect(),
            UpstreamSet::Bytes(r) => r.matches_at(h, s).into_iter().collect(),
        }
    }
}

/// The spans of the groups in `held`, in that order.
fn pick(caps: &[Option<Span>], held: &[usize]) -> Caps {
    held.iter().map(|&g| caps[g]).collect()
}

fn haystacks(c: &Case) -> Vec<Vec<u8>> {
    let mut out: Vec<Vec<u8>> = c.haystacks.iter().map(|h| h.to_vec()).collect();
    if c.origin.starts_with("upstream:") {
        return out;
    }
    let alpha: &[&[u8]] = if c.bytes {
        &[b"a", b"b", b"\xFF", b"\n", b"\xC3"]
    } else {
        &[b"a", b"b", "é".as_bytes(), b"\n"]
    };
    let max = if c.bytes { 3 } else { 4 };
    let mut level: Vec<Vec<u8>> = vec![vec![]];
    out.push(vec![]);
    for _ in 0..max {
        let mut next = Vec::new();
        for p in &level {
            for a in alpha {
                let mut s = p.clone();
                s.extend_from_slice(a);
                next.push(s);
            }
        }
        out.extend(next.iter().cloned());
        level = next;
    }
    out.extend([
        b"ab ba\r\nab".to_vec(),
        b"aaaaaaaaaaaaaaaaaaaab".to_vec(),
        "é aé\nb é".as_bytes().to_vec(),
    ]);
    out
}

/// The disagreements with the oracles.
#[derive(Default)]
struct Report {
    failures: Vec<String>,
    /// Disagreements by the name of the operation.
    counts: std::collections::BTreeMap<String, usize>,
    /// Examples kept for each pattern, so that one pattern cannot fill the
    /// list.
    per_pattern: std::collections::HashMap<&'static str, usize>,
    checks: usize,
}

/// One engine of a case on one haystack.
struct At<'a> {
    case: &'a Case,
    engine: &'a str,
    h: &'a [u8],
}

impl Report {
    fn check<T: PartialEq + std::fmt::Debug>(&mut self, at: &At<'_>, op: &str, got: &T, want: &T) {
        self.checks += 1;
        if got == want {
            return;
        }
        let kind = op.split('(').next().unwrap_or(op).to_string();
        *self.counts.entry(kind).or_default() += 1;
        let shown = self.per_pattern.entry(at.case.pattern).or_default();
        *shown += 1;
        if *shown <= 3 && self.failures.len() < 200 {
            self.failures.push(format!(
                "{} [{}] pattern {:?} engine {} op {} haystack {:?}: got {:?}, want {:?}",
                at.case.origin,
                if at.case.bytes { "bytes" } else { "text" },
                at.case.pattern,
                at.engine,
                op,
                String::from_utf8_lossy(at.h),
                got,
                want
            ));
        }
    }

    /// Checks the operations that start at offset `s`, and each set of
    /// `sets`.
    fn check_offset(
        &mut self,
        at: &At<'_>,
        m: &dyn Dyn,
        sets: &[&dyn DynSet],
        o: &Oracle,
        s: usize,
    ) {
        let h = at.h;
        let held = m.groups();
        self.check(
            at,
            &format!("is_match_at({s})"),
            &m.is_match_at(h, s),
            &o.is_match_at(h, s),
        );
        self.check(
            at,
            &format!("find_at({s})"),
            &m.find_at(h, s),
            &o.find_at(h, s),
        );
        self.check(
            at,
            &format!("captures_at({s})"),
            &m.captures_at(h, s),
            &o.captures_at(h, s).map(|caps| pick(&caps, held)),
        );
        // `regex` documents the offset as engine-dependent and possibly
        // shorter than the leftmost-first end. The contract is: a match
        // exists exactly when upstream finds one, and the offset lies
        // between the start and that end.
        let up_end = o.find_at(h, s).map(|m| m.1);
        self.check(
            at,
            &format!("shortest_match_at({s})"),
            &m.shortest_match_at(h, s)
                .map(|e| up_end.is_some_and(|u| s <= e && e <= u)),
            &up_end.map(|_| true),
        );
        for (i, set) in sets.iter().enumerate() {
            self.check(
                at,
                &format!("set{i}.is_match_at({s})"),
                &set.is_match_at(h, s),
                &o.set_is_match_at(i, h, s),
            );
            self.check(
                at,
                &format!("set{i}.matches_at({s})"),
                &set.matches_at(h, s),
                &o.set_matches_at(i, h, s),
            );
        }
    }

    /// Checks the operations over the whole haystack.
    fn check_haystack(&mut self, at: &At<'_>, m: &dyn Dyn, o: &Oracle) {
        let h = at.h;
        let held = m.groups();
        self.check(at, "is_match", &m.is_match(h), &o.is_match_at(h, 0));
        self.check(at, "find_iter", &m.find_iter(h), &o.find_iter(h));
        self.check(
            at,
            "captures_iter",
            &m.captures_iter(h),
            &o.captures_iter(h)
                .iter()
                .map(|caps| pick(caps, held))
                .collect::<Vec<_>>(),
        );
        self.check(at, "split", &m.split(h), &o.split(h));
        for n in 0..4 {
            self.check(
                at,
                &format!("splitn({n})"),
                &m.splitn(h, n),
                &o.splitn(h, n),
            );
        }
        for (n, rep) in [(0, "[$0|$1|${n1}$$]"), (1, "x"), (2, "")] {
            self.check(
                at,
                &format!("replacen({n}, {rep:?})"),
                &m.replacen(h, n, rep),
                &o.replacen(h, n, rep),
            );
        }
        self.check(
            at,
            "replace_callback",
            &m.replace_callback(h),
            &o.replace_callback(h, held),
        );
    }
}

fn run_case(c: &Case, r: &mut Report) {
    let o = oracle(c);
    let hs = haystacks(c);
    for &(engine, m) in c.engines {
        // The sets do not depend on the backend: check them once.
        let sets = if engine == c.engines[0].0 {
            c.sets
        } else {
            &[]
        };
        for h in &hs {
            let at = At { case: c, engine, h };
            for s in 0..=h.len() {
                r.check_offset(&at, m, sets, &o, s);
            }
            r.check_haystack(&at, m, &o);
        }
    }
}

#[test]
fn differential() {
    let only = std::env::var("TACHYSCAN_DIFF_ONLY").ok();
    let mut r = Report::default();
    let mut cases = 0;
    for c in SHARDS.iter().flat_map(|s| s.0.iter()) {
        if only.as_deref().is_some_and(|o| !c.origin.contains(o)) {
            continue;
        }
        cases += 1;
        run_case(c, &mut r);
    }
    eprintln!(
        "differential: {} cases, {} checks, disagreements by operation: {:?}",
        cases, r.checks, r.counts
    );
    assert!(
        r.failures.is_empty(),
        "{} disagreements (first {}):\n{}",
        r.failures.len(),
        r.failures.len().min(60),
        r.failures[..r.failures.len().min(60)].join("\n")
    );
}

#[test]
fn no_rejections() {
    let rejected: Vec<_> = SHARDS.iter().flat_map(|s| s.1.iter()).collect();
    assert!(
        rejected.is_empty(),
        "patterns upstream accepts and this compiler rejects:\n{rejected:#?}"
    );
}

#[test]
fn must_fail_patterns_are_rejected() {
    // The upstream corpus's `compiles = false` patterns. The shard
    // generator compiled each with this compiler.
    let must_fail: Vec<_> = SHARDS.iter().flat_map(|s| s.2.iter()).collect();
    assert_ne!(
        must_fail.len(),
        0,
        "the upstream corpus has patterns that must fail"
    );
    for (name, p, text, ours_rejects) in must_fail {
        assert!(ours_rejects, "{name}: this compiler accepts {p:?}");
        let up = if *text {
            regex::Regex::new(p).is_err()
        } else {
            regex::bytes::Regex::new(p).is_err()
        };
        assert!(up, "{name}: upstream accepts {p:?}");
    }
}
