import { useEffect, useRef, useState } from "react";
import Board from "./components/Board";
import { getMoveSquares, Position } from "./utils/game";
import { get, post } from "./utils/connect";
import { setHistory } from "./utils/slices/board";
import { useDispatch } from "react-redux";
import { Allotment } from "allotment";
import "allotment/dist/style.css";

function App() {
    const dispatch = useDispatch();

    const [count, setCount] = useState(0);
    const [board, setBoard] = useState(new Position());
    useEffect(() => {
        (async () => {
            const res = await get("board");
            const data = await res.text();
            const position = new Position();
            position.load(data);
            setBoard(position);
        })();
    }, [count]);

    const reset = async () => {
        await post("board", { mfen: "bngkpgnb/llhhhhll/8/8/8/8/LLHHHHLL/BNGPKGNB b - 0 0" });
        dispatch(setHistory([]));
        setCount((c) => c + 1);
    };

    const inputRef = useRef<HTMLInputElement>(null);

    useEffect(() => {
        if (inputRef.current == undefined) {
            return;
        }
        inputRef.current.value = "3";
    }, [inputRef]);

    const [score, setScore] = useState(0);
    const [depth, setDepth] = useState(0);
    const [PV, setPV] = useState([]);

    const getBestMove = async () => {
        if (inputRef.current == undefined) {
            return;
        }
        const value = Number.parseFloat(inputRef.current.value);
        if (Number.isNaN(value)) {
            alert("考慮時間が数値ではありません。");
            return;
        }
        if (value < 0 || 100 < value) {
            alert("考慮時間が適当ではありません。");
            return;
        }
        setCountdown(value);
        setScore(0);
        setDepth(0);
        const res = await post("bestmove", {
            mfen: board.mfen(),
            time: value
        });
        const data = await res.json();
        await post("move", { mfen: data.mfen });
        setScore(data.value);
        setDepth(data.depth);
        setPV(data.pv);
        setCountdown(0);
        dispatch(setHistory(getMoveSquares(data.mfen)));
        setCount((c) => c + 1);
    };

    const [countdown, setCountdown] = useState(0);
    useEffect(() => {
        if (countdown <= 0) {
            return;
        }
        const id = setInterval(() => {
            setCountdown((c) => c - 0.1);
        }, 100);
        return () => clearInterval(id);
    }, [countdown]);

    return (
        <Allotment vertical={true} defaultSizes={[3, 1]}>
            <div className="flex h-full p-2">
                <Board position={board} setCount={setCount} />
                <div className="flex flex-col gap-2 px-2">
                    <button
                        onClick={reset}
                        className="h-12 w-24 border border-black bg-gray-200 p-2 hover:bg-[lightsalmon]">
                        リセット
                    </button>
                    <button
                        onClick={getBestMove}
                        className="h-12 w-24 border border-black bg-gray-200 p-2 hover:bg-[lightsalmon]">
                        最善手
                    </button>
                </div>
            </div>
            <div className="flex h-full gap-2 bg-white p-2">
                <div className="flex flex-col">
                    <label>考慮時間(秒)</label>
                    <input ref={inputRef} className="w-16 border text-right" />
                    <div>{countdown.toFixed(1)}s</div>
                    <div>評価値: {score}</div>
                    <div>深さ: {depth}</div>
                </div>
                <div className="h-full grow">
                    <div className="h-full w-full overflow-y-scroll border border-black">{PV.join(" ")}</div>
                </div>
            </div>
        </Allotment>
    );
}

export default App;
