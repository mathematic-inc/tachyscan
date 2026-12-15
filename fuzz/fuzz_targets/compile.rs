//! Arbitrary patterns: the compiler never panics, accepts every pattern
//! that `regex` accepts, and rejects every pattern that `regex` rejects.
#![no_main]
use libfuzzer_sys::fuzz_target;
use tachyscan_compiler::{Kind, Options, codegen, compile, groups};

fuzz_target!(|data: &[u8]| {
    let Ok(p) = std::str::from_utf8(data) else {
        return;
    };
    if p.len() > 64 {
        return;
    }
    let up = regex::RegexBuilder::new(p).build();
    let opts = Options::new(Kind::Text);
    let ours = compile(p, &opts);
    match (&up, &ours) {
        (Ok(_), Err(e)) => panic!("regex accepts {p:?}; we reject: {}", e.message),
        (Err(e), Ok(_)) => panic!("regex rejects {p:?} ({e}); we accept"),
        _ => {}
    }
    if let Ok(c) = ours {
        // Code generation, with the set planner, must not panic either.
        let k: proc_macro2::TokenStream = "::tachyscan".parse().unwrap();
        let _ = codegen::regex(&c, &k);
        let _ = c.explain().to_string();
        let pair = [c.clone(), c];
        let _ = codegen::regex_set(&pair, &k);
        // A type that holds only some groups makes the others
        // non-capturing: the pattern still compiles.
        let n = groups(p, &opts).unwrap().len() as u32;
        let mut some = opts.clone();
        some.kept_groups = Some((0..n).step_by(2).collect());
        if let Err(e) = compile(p, &some) {
            panic!("{p:?} with groups {:?}: {}", some.kept_groups, e.message);
        }
    }
});
