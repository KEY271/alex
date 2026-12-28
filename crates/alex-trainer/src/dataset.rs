//! Replay the saved games and label quiet positions with a larger search.
use super::{legal, START};
use alex::{
    eval::STAGE3,
    nnue::features,
    position::Position,
    search::{quiet_for_training, search_nodes},
    types::{Side, VALUE_WIN},
};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    fs::File,
    io::{BufRead, BufReader},
    sync::Mutex,
    thread,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

fn label(game: Value, nodes: u64) -> Result<Value> {
    let mut p: Position = START.parse()?;
    let mut seen = HashSet::new();
    let mut rows = Vec::new();
    let mut incomplete = 0;
    let mut mates = 0;
    let opening = game["opening"].as_u64().ok_or("missing opening")? as usize;
    for (ply, m) in game["moves"]
        .as_array()
        .ok_or("missing moves")?
        .iter()
        .enumerate()
    {
        let mv = p.read_move(m.as_str().ok_or("invalid move")?.to_owned())?;
        if !legal(&p).slice(0).iter().any(|m| m.mv == mv) {
            return Err(format!("Illegal move {m} at {p}").into());
        }
        if ply >= opening && seen.insert(p.zobrist_key()) && quiet_for_training(&mut p, &STAGE3) {
            match search_nodes(&mut p, nodes, &STAGE3) {
                None => incomplete += 1,
                Some(info) if info.value.abs() >= VALUE_WIN => mates += 1,
                Some(info) => {
                    let mut us = Vec::new();
                    let mut them = Vec::new();
                    features(&p, |a, b| {
                        us.push(a);
                        them.push(b)
                    });
                    rows.push(json!([
                        p.side == Side::Black,
                        info.value,
                        info.depth,
                        STAGE3.evaluate(&p),
                        us,
                        them
                    ]));
                }
            }
        }
        p.do_move(mv, None);
    }
    Ok(
        json!({"seed":game["seed"],"score":game["black_score"],"reason":game["reason"],"nodes":nodes,"incomplete":incomplete,"mates":mates,"rows":rows}),
    )
}

pub fn generate(path: &str, nodes: u64, workers: usize) -> Result<()> {
    if workers == 0 || nodes == 0 {
        return Err("Expected positive node and worker counts".into());
    }
    let input = Mutex::new(BufReader::new(File::open(path)?).lines());
    thread::scope(|s| {
        let mut handles = Vec::new();
        for _ in 0..workers {
            handles.push(thread::Builder::new().stack_size(16 << 20).spawn_scoped(
                s,
                || -> Result<()> {
                    loop {
                        let line = input.lock().unwrap().next();
                        let Some(line) = line else { return Ok(()) };
                        println!("{}", label(serde_json::from_str(&line?)?, nodes)?);
                    }
                },
            )?);
        }
        for h in handles {
            h.join().unwrap()?;
        }
        Ok(())
    })
}
