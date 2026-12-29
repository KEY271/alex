# MFEN and move notation

Alex represents a position as a single line containing the board, side to move, pieces in hand, and crown transfer counts. To record a game, keep the starting position and the sequence of moves played from it. See the [rules](rules.md) for how the pieces move.

## Positions

The initial position is written as follows.

```text
cngkpgnc/llhhhhll/8/8/8/8/LLHHHHLL/CNGPKGNC b - 0 0
```

Separate the five fields with a single ASCII space. There is no move number.

| Field | Meaning | Format |
|---|---|---|
| 1 | Board | Ranks 8 to 1, each read from file A to H. Separate ranks with `/`. |
| 2 | Side to move | `b` for Black or `w` for White. |
| 3 | Pieces in hand | Black's pieces followed by White's. Use `-` if both hands are empty. |
| 4 | Black's crown transfers | `0` or `2` places the crown on the king, `1` on the prince. |
| 5 | White's crown transfers | Same convention as for Black. |

The bottom left square is `A1` and the top right is `H8`. Encode consecutive empty squares with a digit from `1` to `8`. For example, `B3K3` describes a rank with Black's one-arrow archer on file A, Black's king on file E, and six empty squares. An empty rank is `8`.

### Piece codes

| Piece | Black | White |
|---|---|---|
| Light infantry | L | l |
| Heavy infantry | H | h |
| King | K | k |
| Prince | P | p |
| General | G | g |
| Knight | N | n |
| Arrow | R | r |
| Empty archer | A | a |
| Archer with one arrow | B | b |
| Archer with two arrows | C | c |

The engine writes pieces in hand in the order `L H G N R A l h g n r a`, omitting absent pieces and spaces. Group identical pieces together. For two or more pieces, place a single digit from 2 to 8 **after** the piece code. For example, `R2Al` gives Black two arrows and an empty archer, and White one light infantry piece. Record a loaded archer in hand as an empty archer and separate arrows. Kings and princes never appear in hand.

Each side must have the piece indicated by its crown transfer count on the board. A successful parse does not guarantee that the position is reachable from the initial position. When setting up a game, the server also rejects a position if the side that just moved is in check.

## Moves

A square consists of an uppercase file letter and a rank digit. Both sides use the same coordinates. The board determines captures, so there is no capture marker.

| Action | Format | Example |
|---|---|---|
| Move | Origin + destination | `B1A3` (a knight in the initial position) |
| Shoot | Archer square + target + `S` | `A1A2S` |
| Return | Arrow square + friendly archer square | `A2A1` |
| Drop | Empty square + piece code | `F3C` (Black's two-arrow archer), `F6l` (White's light infantry) |
| Supply | Friendly archer square + `R` for Black or `r` for White | `A1R` |
| Standalone crown transfer | `D` | `D` (same side to move) |
| Transfer combined with a move | Append `D` to the move | `A1A2SD` (transfer, shoot, then pass the turn) |

The same string can describe different actions depending on the position. Two squares can indicate an arrow returning to a friendly archer. Likewise, `F3R` drops an arrow if F3 is empty, or supplies Black's archer on F3 if it has room for another arrow.

### Example 1 — Playing from the initial position

```text
B1A3 G7G6
```

Black moves a knight from B1 to A3. White advances a light infantry piece from G7 to G6. The resulting position is

```text
cngkpgnc/llhhhh1l/6l1/8/8/N7/LLHHHHLL/C1GPKGNC b - 0 0
```

If the game starts with `D A2A3` instead, both entries belong to Black. White gets the turn only after `A2A3`, and the last four fields become `w - 1 0`.

### Example 2 — Moving, shooting, supplying, and dropping

Each row below starts from the same position. Black has a one-arrow archer on A1.

```text
3k4/8/8/8/8/8/8/B3K3 b R2Al 0 0
```

| Move | Resulting position |
|---|---|
| `A1A2` | `3k4/8/8/8/8/8/B7/4K3 w R2Al 0 0` |
| `A1A2S` | `3k4/8/8/8/8/8/R7/A3K3 w R2Al 0 0` |
| `A1R` | `3k4/8/8/8/8/8/8/C3K3 w RAl 0 0` |
| `F3C` | `3k4/8/8/8/8/5C2/8/B3K3 w l 0 0` |

After `A1A2S D8D7`, Black can return the arrow with `A2A1`. In the last row, `F3C` spends everything in Black's hand, leaving only White's light infantry piece in hand.

### Example 3 — Transferring the crown and shooting

```text
3kb3/8/8/8/8/8/8/B2PK3 b - 0 0
```

White's archer on E8 checks Black's king on E1. Black can play `A1A2SD` to transfer the crown to the prince on D1 and shoot from A1 to A2. The transfer and shot count as one move.

```text
3kb3/8/8/8/8/8/R7/A2PK3 w - 1 0
```

### Example 4 — Protecting an attacked recipient

```text
k2bb3/8/8/8/8/8/4G3/3PK3 b - 0 0
```

The D8 archer attacks the prince on D1. The general on E2 shields the king on E1 from the E8 archer. Black can play `E2D2D` to transfer the crown and shield the prince in one action. The former king is now exposed. Neither `E2D2` nor standalone `D` is legal here.

## Implementation notes

- **HTTP.** The meaning of `mfen` depends on the message. It holds the current position in a game snapshot and a move in a `POST /api/move` request or analysis response. To play a move, send an exact string from the `legal` array returned by `GET /api/game`. The analysis result `resign` means the search returned no best move. It cannot be added to the game record.
- **Rust.** Parse the position into a `Position`, then call its `read_move` method to decode a move. Check legality separately. To format a move, pass the side to move before the action to `move_to_mfen`. This also formats standalone transfers as `D`.
- **CLI.** Use `position startpos moves B1A3 G7G6` or `position mfen <position> moves <move list>`. The `moves` keyword is required even for an empty list. Each move must match its legal MFEN notation exactly, including the case of piece codes. An invalid position or move rejects the entire command and preserves the previous position.

See [position and move parsing](../crates/alex/src/position.rs), [move formatting](../crates/alex/src/types.rs), [GUI position decoding](../client/src/utils/game.ts), and [CLI input parsing](../crates/alex-cli/src/main.rs).
