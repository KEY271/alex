# Rules of Macedonian shogi in Alex

This guide describes the moves available in the current Alex GUI. The rules have not been checked against the original manga, *Historie*. See [MFEN and move notation](mfen.md) for the symbols used in game records.

## Objective and starting position

The goal is to checkmate the opponent's **crowned piece**. Each king starts with the crown. A player can transfer the crown to the prince, so trapping the king alone may be insufficient for checkmate.

Black plays first and starts at the bottom of the 8 × 8 board. Black moves forward toward higher rank numbers, White toward lower ones.

```text
    A B C D E F G H
 8  c n g k p g n c  White
 7  l l h h h h l l
 6  . . . . . . . .
 5  . . . . . . . .
 4  . . . . . . . .
 3  . . . . . . . .
 2  L L H H H H L L
 1  C N G P K G N C  Black
```

Uppercase letters represent Black's pieces, lowercase letters White's, and dots empty squares. Black's king starts on E1 and prince on D1. White's king starts on D8 and prince on E8. Each corner holds an archer with two arrows. Neither player has pieces in hand.

Players take turns moving a piece, dropping a piece from hand, shooting an arrow, returning an arrow, or supplying an archer. Transferring the crown alone does not end the turn.

## Piece movement

Directions are relative to the player who owns the piece. Moving onto an enemy piece captures it. A friendly piece blocks the destination. There is no promotion.

| Piece | Code | Movement |
|---|---|---|
| Light infantry | L | One square forward. In enemy territory, also one square to either side. |
| Heavy infantry | H | Like light infantry, plus two squares forward if the intervening square is empty. Can capture on the second square. |
| King | K | One square in any of the eight directions. |
| Prince | P | One square straight forward or along any of the four diagonals. |
| General | G | One square forward, backward, sideways, or diagonally forward. |
| Knight | N | Two squares along one axis and one along the other, in any direction. Jumps over intervening pieces. |
| Archer | A, B, C | One square horizontally or vertically. A loaded archer can also shoot. |
| Arrow | R | No ordinary move. Can return to a friendly archer. |

**Enemy territory** consists of the three ranks closest to the opponent, ranks 6–8 for Black and 1–3 for White. The starting square determines whether infantry can move sideways. For example, after Black advances a light infantry piece from C5 to C6, it can move to B6 or D6 on a later turn.

## Archers and arrows

An archer carries up to two arrows. In the GUI, an archer with no number is empty (A). The numbers 1 and 2 indicate one arrow (B) and two arrows (C). When an archer moves, it carries its loaded arrows with it.

| Action | Select in the GUI | Result |
|---|---|---|
| Shoot | Loaded archer, then target square | The archer stays in place and loses one arrow. A friendly arrow lands on the target square. |
| Return | Friendly arrow on the board, then friendly archer | The arrow leaves the board and the archer gains one arrow. Any eligible archer can receive it, including one that did not fire it. |
| Supply | Arrow in hand, then friendly archer | The archer gains one arrow from hand. |

Shots and returns travel any distance along a rank, file, or diagonal. The path must be clear. A shot can land on an empty square or capture the first enemy piece along the path. A return or supply requires an archer with room for another arrow.

For example, with a one-arrow archer on A1 and A2 empty, selecting A2 can offer two choices. Moving leaves a one-arrow archer on A2. Shooting leaves an empty archer on A1 and an arrow on A2.

## Pieces in hand

Captured pieces become available to the capturing player. A captured uncrowned king or prince is removed from play and never goes into hand. Capturing a loaded archer gives the player an empty archer and its arrows as separate pieces in hand.

- Drop a piece on an **empty square outside enemy territory**, ranks 1–5 for Black or 4–8 for White. Multiple light infantry pieces may occupy the same file.
- When dropping an archer, you can load up to two arrows from hand as part of the drop. This spends the archer and the chosen number of arrows.
- You can drop an arrow by itself. Supplying an archer already on the board is allowed even in enemy territory.

## Check and crown transfers

A player is in check when the opponent attacks the crowned piece. To escape check, move the crowned piece to safety, capture the attacker, block an archer's shot or a two-square infantry advance, or transfer the crown when possible. You cannot end your turn with your crowned piece under attack.

A crown transfer changes which piece must be protected. Both pieces keep their positions and movement rules. Each side can transfer the crown **at most twice**, from king to prince and then back to king. The recipient must be on the board. Alex treats a combined transfer and move as one action. Only the new crown's safety on the final board matters. Even if both pieces start under attack, the player can transfer and move the new crown, capture an attacker or block an attack in the same turn. For example, losing the prince before the first transfer leaves the crown on the king for the rest of the game.

- **Combined transfer.** Press **譲位** to show moves that leave the new crown safe. Select the piece and destination to commit both actions in one record entry, or press **取消** to cancel the transfer selection.
- **Standalone transfer.** The CLI and API also accept the older standalone `D` notation when the recipient is already safe. This occupies a separate record entry and keeps the same side to move.

## End of the game

The GUI displays check and the absence of legal moves separately. Both indicators together mean checkmate. In the main search, the engine scores a position with no legal moves as a loss for the side to move even outside check. The game also ends when the same position occurs for the third time, counting the starting position. The board, both hands, side to move and both crown transfer counts must match. The moves between occurrences may differ.

If exactly one player gave check on every one of their turns from the first occurrence through the third, that player loses for perpetual check. Otherwise the result is a draw. The GUI shows the outcome and stops play. You can return to an earlier position to try a different continuation.

For the implementation, see [attack patterns](../crates/alex/src/bitboard.rs), [legal move generation](../crates/alex/src/movegen.rs), [position updates](../crates/alex/src/position.rs), and [standalone crown transfers in the server](../crates/alex-server/src/api.rs).
