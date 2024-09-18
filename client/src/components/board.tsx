import { useState } from "react";
import { PieceType, Position, Side } from "../utils/game";
import Dialog from "./Dialog";
import Piece from "./Piece";
import { post } from "../utils/connect";
import { useDispatch } from "react-redux";
import { setHistory } from "../utils/slices/board";
import { useSelector } from "../utils/store";

type BoardProps = {
    position: Position;
    setCount: React.Dispatch<React.SetStateAction<number>>;
};

class State {
    selected: number;
    movables: number[];
    side: number;
    hand: PieceType;

    constructor(selected: number, movables: number[], side: number, hand: PieceType) {
        this.selected = selected;
        this.movables = movables;
        this.side = side;
        this.hand = hand;
    }
}

function Board(props: BoardProps) {
    const { position, setCount } = props;

    const dispatch = useDispatch();
    const history = useSelector((state) => state.board.history);

    const [isShootDialogOpen, setShootDialogOpen] = useState(false);
    const [shootAction, setShootAction] = useState<{ fn: (res: boolean) => () => void }>({ fn: () => () => {} });
    const [putCandidates, setPutCandidates] = useState<[string, number][]>([]);
    const [putAction, setPutAction] = useState<{ fn: (res: number) => () => void }>({ fn: () => () => {} });
    const [isDemiseDialogOpen, setDemiseDialogOpen] = useState(false);
    const [isPutDialogOpen, setPutDialogOpen] = useState(false);
    const demiseAction = (res: boolean) => async () => {
        setDemiseDialogOpen(false);
        if (res) {
            await post("move", { mfen: "D" });
            setState(new State(-1, [], Side.None, 0));
            setCount((c) => c + 1);
        }
    };

    const [state, setState] = useState<State>(new State(-1, [], Side.None, 0));

    const board = Array(64)
        .fill(0)
        .map((_, i) => {
            const iy = Math.floor((63 - i) / 8);
            const ix = i % 8;
            const j = iy * 8 + ix;
            const [pt, side] = position.piece(ix, iy);
            let puttable =
                side == Side.None && ((state.side == Side.Black && iy <= 4) || (state.side == Side.White && iy >= 3));
            if (state.side != Side.None) {
                const count =
                    position.side == Side.Black ? position.hand_black[state.hand] : position.hand_white[state.hand];
                if (
                    state.hand == PieceType.Arrow &&
                    side == state.side &&
                    count > 0 &&
                    (pt == PieceType.Archer0 || pt == PieceType.Archer1)
                ) {
                    puttable = true;
                }
            }
            const onClick = async () => {
                if (state.movables.includes(j)) {
                    const from = position.square(state.selected);
                    const to = position.square(j);
                    let mfen = from + to;
                    const pt2 = position.piece_index(state.selected)[0];
                    if (pt2 == PieceType.Archer1 || pt2 == PieceType.Archer2) {
                        if (state.movables.filter((v) => v == j).length == 2) {
                            setShootAction({
                                fn: (res: boolean) => async () => {
                                    mfen += res ? "S" : "";
                                    setShootDialogOpen(false);
                                    await post("move", { mfen: mfen });
                                    dispatch(setHistory([state.selected, j]));
                                    setState(new State(-1, [], Side.None, 0));
                                    setCount((c) => c + 1);
                                }
                            });
                            setShootDialogOpen(true);
                            return;
                        }
                        mfen += "S";
                    }
                    await post("move", { mfen: mfen });
                    dispatch(setHistory([state.selected, j]));
                    setState(new State(-1, [], Side.None, 0));
                    setCount((c) => c + 1);
                    return;
                }
                if (puttable) {
                    const to = position.square(j);
                    const hand = position.side == Side.Black ? position.hand_black : position.hand_white;
                    const typ = position.piece_mfen(state.hand, position.side);
                    if (state.hand == PieceType.Archer0 && hand[PieceType.Arrow] > 0) {
                        if (hand[PieceType.Arrow] >= 2) {
                            setPutCandidates([
                                ["0本", 0],
                                ["1本", 1],
                                ["2本", 2]
                            ]);
                        } else {
                            setPutCandidates([
                                ["0本", 0],
                                ["1本", 1]
                            ]);
                        }
                        setPutAction({
                            fn: (res) => async () => {
                                setPutDialogOpen(false);
                                await post("move", { mfen: to + String.fromCharCode(typ.charCodeAt(0) + res) });
                                dispatch(setHistory([j]));
                                setState(new State(-1, [], Side.None, 0));
                                setCount((c) => c + 1);
                            }
                        });
                        setPutDialogOpen(true);
                        return;
                    }
                    await post("move", { mfen: to + typ });
                    dispatch(setHistory([j]));
                    setState(new State(-1, [], Side.None, 0));
                    setCount((c) => c + 1);
                    return;
                }
                dispatch(setHistory([]));
                if (side != position.side) {
                    setState(new State(-1, [], Side.None, 0));
                } else {
                    const movables = position.movable(ix, iy);
                    setState(new State(j, movables, Side.None, 0));
                }
            };
            const demise = side == Side.None ? 0 : position.demise[side - 1];
            return (
                <div
                    key={j}
                    data-border={iy == 3 || iy == 5}
                    className="box-border border-b-2 border-r-2 border-black bg-[bisque]
                        data-[border=true]:border-b-red-600">
                    <div
                        onClick={onClick}
                        data-rev={side == Side.White}
                        data-piece={side == position.side || state.movables.includes(j) || puttable}
                        data-selected={state.selected == j}
                        data-movable={state.movables.includes(j) || puttable}
                        data-history={history.includes(j)}
                        className="flex aspect-square h-full w-full select-none items-center justify-center border-2
                            border-[bisque] data-[rev=true]:rotate-180 data-[piece=true]:cursor-pointer
                            data-[history=true]:border-[lightsalmon] data-[movable=true]:border-[darksalmon]
                            data-[selected=true]:border-red-500 data-[history=true]:bg-[lightsalmon]
                            data-[movable=true]:bg-[darksalmon]">
                        {pt == PieceType.None ? <></> : <Piece pt={pt} demise={demise} />}
                    </div>
                </div>
            );
        });
    const file = [..."ABCDEFGH"].map((v, i) => {
        return (
            <div key={i} className="flex select-none items-center justify-center">
                {v}
            </div>
        );
    });
    const rank = Array(8)
        .fill(0)
        .map((_, i) => {
            return (
                <div key={i} className="flex select-none items-center justify-center">
                    {8 - i}
                </div>
            );
        });
    const hand = (side: Side) => {
        const hand = side == Side.Black ? position.hand_black : position.hand_white;
        const pts = [
            PieceType.Archer0,
            PieceType.Arrow,
            PieceType.Knight,
            PieceType.General,
            PieceType.Heavy,
            PieceType.Light
        ];
        return pts.map((pt, i) => {
            const n = hand[pt];
            if (n == 0) {
                const onClick = () => {
                    if (position.side == side) {
                        dispatch(setHistory([]));
                        setState(new State(-1, [], Side.None, 0));
                    }
                };
                return (
                    <div key={i} onClick={onClick} className="flex w-fit">
                        <div
                            data-selected={side == state.side && i == state.hand}
                            className="aspect-square h-full"></div>
                        <div className="h-full w-5"></div>
                    </div>
                );
            } else {
                const count = n == 1 ? "" : n.toString();
                const onClick = () => {
                    if (position.side == side) {
                        dispatch(setHistory([]));
                        setState(new State(-1, [], side, pt));
                    } else {
                        dispatch(setHistory([]));
                        setState(new State(-1, [], Side.None, 0));
                    }
                };
                return (
                    <div
                        key={i}
                        data-selected={side == state.side && pt == state.hand}
                        className="flex w-fit cursor-pointer data-[selected=true]:bg-red-500"
                        onClick={onClick}>
                        <div className="aspect-square h-full border-2 border-transparent">
                            <Piece pt={pt} demise={0} />
                        </div>
                        <div className="h-full w-5 text-base">{count}</div>
                    </div>
                );
            }
        });
    };
    const demise = (side: Side) => {
        let disabled = true;
        if (position.side == side && position.demise[side - 1] < 2) {
            const search = position.demise[side - 1] % 2 == 0 ? PieceType.Prince : PieceType.King;
            for (let i = 0; i < 64; i++) {
                const [pt, s] = position.piece_index(i);
                if (s != side) {
                    continue;
                }
                if (pt == search) {
                    disabled = false;
                    break;
                }
            }
        }
        return (
            <button
                data-rev={side == Side.White}
                disabled={disabled}
                className="border border-black bg-gray-200 p-1 data-[rev=true]:rotate-180
                    hover:[&:not([disabled])]:bg-[lightsalmon]"
                onClick={() => {
                    setDemiseDialogOpen(true);
                }}>
                譲位
            </button>
        );
    };
    return (
        <>
            <Dialog
                text="矢を打ちますか？"
                isOpen={isShootDialogOpen}
                onClose={() => {
                    setShootDialogOpen(false);
                }}
                candidates={[
                    ["はい", true],
                    ["いいえ", false]
                ]}
                action={shootAction.fn}
            />
            <Dialog
                text="何本の矢を装填しますか？"
                isOpen={isPutDialogOpen}
                onClose={() => {
                    setPutDialogOpen(false);
                }}
                candidates={putCandidates}
                action={putAction.fn}
            />
            <Dialog
                text="本当に譲位しますか？"
                isOpen={isDemiseDialogOpen}
                onClose={() => {
                    setDemiseDialogOpen(false);
                }}
                candidates={[
                    ["はい", true],
                    ["いいえ", false]
                ]}
                action={demiseAction}
            />
            <div className="flex h-full w-fit gap-2">
                <div className="flex h-full rotate-180 flex-col justify-end gap-1">
                    <div
                        data-show={position.side == Side.White}
                        className="rotate-180 border border-black bg-blue-700 text-center text-white
                            data-[show=false]:hidden">
                        後手番
                    </div>
                    <div className="rotate-180 border border-black bg-white px-1">☖ 後手</div>
                    {demise(Side.White)}
                    <div className="grid h-[calc((100%-40px)/8*6)] w-fit grid-rows-6 bg-[goldenrod]">
                        {hand(Side.White)}
                    </div>
                </div>
                <div className="flex aspect-square h-full flex-col bg-[bisque]">
                    <div className="grid h-5 w-full grid-cols-8 px-5">{file}</div>
                    <div className="flex w-fit flex-grow">
                        <div className="grid h-full w-5 grid-rows-8">{rank}</div>
                        <div
                            className="box-border grid aspect-square h-full flex-grow grid-cols-8 grid-rows-8 border-l-2
                                border-t-2 border-black">
                            {board}
                        </div>
                        <div className="grid h-full w-5 grid-rows-8">{rank}</div>
                    </div>
                    <div className="grid h-5 w-full grid-cols-8 px-5">{file}</div>
                </div>
                <div className="flex h-full flex-col justify-end gap-1">
                    <div
                        data-show={position.side == Side.Black}
                        className="border border-black bg-blue-700 text-center text-white data-[show=false]:hidden">
                        先手番
                    </div>
                    <div className="border border-black bg-white px-1">☗ 先手</div>
                    {demise(Side.Black)}
                    <div className="grid h-[calc((100%-40px)/8*6)] w-fit grid-rows-6 bg-[goldenrod]">
                        {hand(Side.Black)}
                    </div>
                </div>
            </div>
        </>
    );
}

export default Board;
