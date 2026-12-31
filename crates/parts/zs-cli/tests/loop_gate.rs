//! `zs loop` as the gate calls it: its exit codes are the contract with `tools/gates.sh`.

use std::path::Path;
use std::process::{Command, Output};
use zs_connect::providers::jlcpcb;
use zs_connect::replay::{ReplaySet, Request};

fn zs(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_zs"))
        .current_dir(dir)
        .env("ZS_SEEDS", dir.join("seeds.toml"))
        .env("ZS_HOME", dir.join("must-stay-untouched"))
        .args(["loop", "--replay", "set"])
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn exit_codes() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let data = dir.join("data/loop");
    std::fs::create_dir_all(&data).unwrap();
    let committed = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../parts/data/loop/tolerances.toml");
    std::fs::copy(committed, data.join("tolerances.toml")).unwrap();
    std::fs::write(
        dir.join("seeds.toml"),
        "[connections.jlcpcb]\nper_keyword = 1\nkeywords = [\"x\"]\n",
    )
    .unwrap();
    let set = ReplaySet::create(&dir.join("set")).unwrap();
    let answer = serde_json::json!({ "code": 200, "data": { "componentPageInfo": { "list": [{
        "componentCode": "C1", "componentModelEn": "ODD-1", "componentBrandEn": "Example Semi",
        "componentSpecificationEn": "FOOBAR",
    }] } } });
    set.put(
        &Request::post(jlcpcb::URL, &jlcpcb::request("x", 1, 1)),
        Ok(answer.to_string().as_bytes()),
        "made up",
    )
    .unwrap();
    let manifest = |set: &ReplaySet| {
        let json = serde_json::to_vec(&set.manifest().unwrap()).unwrap();
        std::fs::write(data.join("replay.json"), json).unwrap();
    };
    manifest(&set);

    let code = |o: &Output| o.status.code().unwrap();
    let o = zs(dir, &["--write-baseline"]);
    assert_eq!(code(&o), 0, "{}", String::from_utf8_lossy(&o.stderr));
    let o = zs(dir, &["--baseline"]);
    assert_eq!(code(&o), 0, "{}", String::from_utf8_lossy(&o.stdout));

    let file = data.join("baseline.json");
    let text = std::fs::read_to_string(&file).unwrap();
    let mut json: serde_json::Value = serde_json::from_str(&text).unwrap();
    let part = json["parts"]
        .as_object_mut()
        .unwrap()
        .values_mut()
        .next()
        .unwrap();
    assert_eq!(part["answers"]["footprint"]["answer"], "impossible");
    part["answers"]["footprint"] = serde_json::json!({ "answer": "ready", "route": "generate.footprint" });
    std::fs::write(&file, json.to_string()).unwrap();
    let o = zs(dir, &["--baseline"]);
    assert_eq!(code(&o), 1, "a regression");
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(out.contains("answer:footprint:"), "{out}");

    std::fs::write(
        data.join("accepted.toml"),
        "[[accept]]\nfinding = \"answer:footprint:*\"\nreason = \"on purpose\"\nmax = 1\n",
    )
    .unwrap();
    assert_eq!(code(&zs(dir, &["--baseline"])), 0, "accepted");

    set.put(&Request::get("https://a/b"), Ok(b"new"), "made up")
        .unwrap();
    let o = zs(dir, &["--baseline"]);
    assert_eq!(code(&o), 2, "another set cannot be compared");
    assert!(!dir.join("must-stay-untouched").exists());
}
