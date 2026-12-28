use alex::{
    position::{Position, Repetition},
    search::search,
    types::move_to_mfen,
};
use nom::{
    branch::alt,
    bytes::complete::{is_a, tag},
    character::complete::{space0, space1, u32},
    combinator::{opt, rest, value},
    number::complete::double,
    sequence::preceded,
    IResult,
};

enum Command {
    UMI,
    IsReady,
    NewGame,
    Position(String, Vec<String>),
    Go(f64, bool),
    Perft(usize, bool),
}

fn umi(s: &str) -> IResult<&str, Command> {
    let (s, _) = tag("umi")(s)?;
    Ok((s, Command::UMI))
}

fn isready(s: &str) -> IResult<&str, Command> {
    let (s, _) = tag("isready")(s)?;
    Ok((s, Command::IsReady))
}

fn new_game(s: &str) -> IResult<&str, Command> {
    let (s, _) = tag("uminewgame")(s)?;
    Ok((s, Command::NewGame))
}

fn mfen(s: &str) -> IResult<&str, String> {
    let (s, _) = tag("mfen")(s)?;
    let (s, _) = space1(s)?;
    let (s, board) = is_a("12345678/LHKPGNRABClhkpgnrabc")(s)?;
    let (s, _) = space1(s)?;
    let (s, side) = alt((tag("b"), tag("w")))(s)?;
    let (s, _) = space1(s)?;
    let (s, hand) = is_a("12345678-LHKPGNRAlhkpgnra")(s)?;
    let (s, _) = space1(s)?;
    let (s, demise_black) = alt((tag("0"), tag("1"), tag("2")))(s)?;
    let (s, _) = space1(s)?;
    let (s, demise_white) = alt((tag("0"), tag("1"), tag("2")))(s)?;
    Ok((
        s,
        format!(
            "{} {} {} {} {}",
            board, side, hand, demise_black, demise_white
        ),
    ))
}

fn position(s: &str) -> IResult<&str, Command> {
    let startpos = "bngkpgnb/llhhhhll/8/8/8/8/LLHHHHLL/BNGPKGNB b - 0 0".to_string();
    let (s, _) = tag("position")(s)?;
    let (s, _) = space1(s)?;
    let (s, mfen) = alt((value(startpos, tag("startpos")), mfen))(s)?;
    let (s, _) = space1(s)?;
    let (s, _) = tag("moves")(s)?;
    let (s, moves) = opt(preceded(space1, rest))(s)?;
    let moves = moves
        .unwrap_or_default()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    Ok((s, Command::Position(mfen, moves)))
}

fn replay(mfen: &str, moves: &[String]) -> Result<Position, String> {
    let mut p: Position = mfen.parse()?;
    if p.is_attacked(p.crown_sq(!p.side), !p.side) {
        return Err("The previous player left the crown in check.".into());
    }
    for name in moves {
        if p.repetition().is_some() {
            return Err("info string game ended by repetition".into());
        }
        let mv = p
            .playable_moves()
            .into_iter()
            .find(|&mv| move_to_mfen(mv, p.side) == *name)
            .ok_or_else(|| format!("illegal move: {name}"))?;
        p.do_move(mv, None);
    }
    Ok(p)
}

fn go(s: &str) -> IResult<&str, Command> {
    let (s, _) = tag("go")(s)?;
    let (s, _) = space1(s)?;
    let (s, time) = double(s)?;
    let (s, stats) = opt(preceded(space1, tag("stats")))(s)?;
    Ok((s, Command::Go(time, stats.is_some())))
}

fn perft(s: &str) -> IResult<&str, Command> {
    let (s, _) = tag("perft")(s)?;
    let (s, _) = space1(s)?;
    let (s, depth) = u32(s)?;
    let (s, _) = space0(s)?;
    let (s, debug) = opt(tag("debug"))(s)?;
    Ok((s, Command::Perft(depth as usize, debug.is_some())))
}

fn command(s: &str) -> IResult<&str, Command> {
    alt((new_game, umi, isready, position, go, perft))(s)
}

fn main() {
    let mut position = None;
    loop {
        let mut input = String::new();
        if std::io::stdin().read_line(&mut input).unwrap() == 0 {
            break;
        }
        let input = input.trim();
        if let Ok(("", cmd)) = command(input) {
            match cmd {
                Command::UMI => println!("umiok"),
                Command::IsReady => println!("readyok"),
                Command::NewGame => {}
                Command::Position(mfen, moves) => match replay(&mfen, &moves) {
                    Ok(p) => position = Some(p),
                    Err(error) => println!("{error}"),
                },
                Command::Go(time, stats) => {
                    if let Some(position) = &mut position {
                        if let Some(result) = position.repetition() {
                            let outcome = match result {
                                Repetition::Draw => "draw",
                                Repetition::PerpetualCheck { loser } if loser == position.side => {
                                    "resign"
                                }
                                Repetition::PerpetualCheck { .. } => "win",
                            };
                            println!("bestmove {outcome}");
                            continue;
                        }
                        let mv = search(position, time);
                        if let Some(info) = mv {
                            if stats {
                                println!(
                                    "info stats {}",
                                    serde_json::json!({
                                        "iterations": info.iterations,
                                        "stats": info.stats,
                                        "nodes": info.nodes,
                                        "rates": info.rates(),
                                    })
                                );
                            }
                            println!(
                                "info depth {} seldepth {} nodes {} nps {} time {} hashfull {}",
                                info.depth,
                                info.seldepth,
                                info.nodes,
                                info.nps,
                                info.elapsed.as_millis(),
                                info.hashfull
                            );
                            println!("info score cp {}", info.value);
                            println!("bestmove {}", move_to_mfen(info.mv, position.side));
                        } else {
                            println!("bestmove resign");
                        }
                    }
                }
                Command::Perft(depth, debug) => {
                    if let Some(position) = &mut position {
                        let nodes = alex::perft::perft(position, depth, debug);
                        println!("nodes: {}", nodes);
                    }
                }
            }
        } else {
            println!("unknown command: {}", input);
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(input: &str) -> Result<Position, String> {
        let ("", Command::Position(mfen, moves)) = command(input).unwrap() else {
            panic!("Incomplete position command: {input}");
        };
        replay(&mfen, &moves)
    }

    #[test]
    fn statistics_are_opt_in() {
        assert!(matches!(command("go 5"), Ok(("", Command::Go(5.0, false)))));
        assert!(matches!(
            command("go 0.5 stats"),
            Ok(("", Command::Go(0.5, true)))
        ));
    }

    #[test]
    fn rejects_illegal_moves_and_invalid_tokens() {
        for (mfen, name) in [
            ("k7/8/8/8/4H3/8/8/4K3 b - 0 0", "E4E2"),
            ("k7/8/8/8/8/8/8/4K3 b H 0 0", "E6H"),
            ("k7/8/8/8/8/8/8/4K3 w h 0 0", "E3h"),
            ("k7/8/8/8/8/8/8/4K3 b - 0 0", "D"),
            ("k2b4/8/8/8/8/8/8/3PK3 b - 0 0", "D"),
            ("k7/8/8/8/8/8/8/3PK3 b - 2 0", "D"),
            ("k3b3/8/8/8/8/8/8/L3K3 b - 0 0", "A1A2"),
            ("3k4/8/8/8/8/8/8/B3K3 b R 0 0", "A1H"),
            ("3k4/8/8/8/8/8/8/B3K3 b R 0 0", "A1A2S!"),
        ] {
            assert_eq!(
                setup(&format!("position mfen {mfen} moves {name}")).err(),
                Some(format!("illegal move: {name}"))
            );
        }
        assert!(setup("position startpos moves B1A3 bad").is_err());
        assert!(setup("position mfen 8/8/8/8/8/8/8/8 b - 0 0 moves").is_err());
        assert!(setup("position mfen k7/8/8/8/8/8/8/B3K3 b - 0 0 moves").is_err());
    }

    #[test]
    fn full_move_notation_and_crown_transfers() {
        let p = setup("position mfen 3k4/8/8/8/8/8/8/B3K3 b Rl 0 0 moves A1R F6l").unwrap();
        assert_eq!(p.to_string(), "3k4/8/5l2/8/8/8/8/C3K3 b - 0 0");
        let base = "position mfen 3kb3/8/8/8/8/8/8/B2PK3 b - 0 0 moves";
        let combined = setup(&format!("{base} A1A2SD")).unwrap();
        let separate = setup(&format!("{base} D A1A2S")).unwrap();
        assert_eq!(combined.to_string(), "3kb3/8/8/8/8/8/R7/A2PK3 w - 1 0");
        assert_eq!(combined.to_string(), separate.to_string());
        assert!(setup("position startpos moves D A2A3").is_ok());
        let pinned = "position mfen k2bb3/8/8/8/8/8/4G3/3PK3 b - 0 0 moves";
        assert!(setup(&format!("{pinned} D E2D2")).is_err());
        assert!(setup(&format!("{pinned} E2F2D")).is_err());
        let saved = setup(&format!("{pinned} E2D2D")).unwrap();
        assert_eq!(saved.to_string(), "k2bb3/8/8/8/8/8/3G4/3PK3 w - 1 0");
    }
}
