import { useEffect, useRef, useState } from "react";
import { Variation } from "../utils/connect";
import { Position } from "../utils/game";
import Board from "./board";

export type Replay = { line: Variation; rank: number; flipped: boolean };

export default function ReplayDialog({ line, rank, flipped, onClose }: Replay & { onClose: () => void }) {
    const dialog = useRef<HTMLDialogElement>(null);
    const active = useRef<HTMLButtonElement>(null);
    const toggle = useRef<HTMLButtonElement>(null);
    const [current, setCurrent] = useState(0);
    const [running, setRunning] = useState(false);
    const end = line.notation.length;
    const move = line.notation[current - 1];
    const position = new Position(line.positions[current]);
    const game = { moves: [line.mfen, ...line.pv], current, legal: [] };

    useEffect(() => {
        dialog.current?.showModal();
        toggle.current?.focus();
    }, []);

    useEffect(() => {
        active.current?.scrollIntoView({ block: "nearest", inline: "nearest" });
    }, [current]);

    useEffect(() => {
        if (!running) return;
        const timer = window.setTimeout(() => {
            setCurrent(current + 1);
            if (current + 1 === end) setRunning(false);
        }, 1000);
        return () => window.clearTimeout(timer);
    }, [current, end, running]);

    function seek(index: number) {
        setRunning(false);
        setCurrent(Math.max(0, Math.min(index, end)));
        // Keep keyboard navigation inside the dialog when a step button becomes disabled.
        if (index <= 0 || index >= end) toggle.current?.focus({ preventScroll: true });
    }

    function playPause() {
        if (current === end) setCurrent(0);
        setRunning(!running);
    }

    const control = "rounded border border-slate-300 px-2 py-2 enabled:hover:bg-blue-50 disabled:text-slate-400";
    return (
        <dialog
            ref={dialog}
            aria-labelledby="replay-title"
            onClose={onClose}
            onKeyDown={(event) => {
                if (event.altKey || event.ctrlKey || event.metaKey) return;
                switch (event.key) {
                    case "ArrowLeft":
                        seek(current - 1);
                        break;
                    case "ArrowRight":
                        seek(current + 1);
                        break;
                    case "Home":
                        seek(0);
                        break;
                    case "End":
                        seek(end);
                        break;
                    default:
                        return;
                }
                event.preventDefault();
            }}
            className="replay w-[46rem] max-w-[96vw] rounded-xl text-slate-900 shadow-xl backdrop:bg-slate-950/50">
            <header className="flex items-center gap-3 border-b px-3 py-2">
                <h2 id="replay-title" className="font-bold">
                    読み筋再生
                </h2>
                <span className="text-sm text-slate-600">
                    {rank}位 ・ 評価値 {line.value > 0 ? "+" : ""}
                    {line.value}
                </span>
                <button
                    className="ml-auto rounded px-2 py-1 text-sm hover:bg-slate-100"
                    onClick={() => dialog.current?.close()}>
                    閉じる
                </button>
            </header>
            <div className="flex justify-center bg-slate-100 py-2">
                <Board game={game} position={position} flipped={flipped} disabled />
            </div>
            <div className="flex flex-col gap-2 p-3 text-sm">
                <div role="status" className="flex items-baseline gap-2">
                    <span className="shrink-0 tabular-nums text-slate-600">
                        {current} / {end} 手
                    </span>
                    <strong className="shrink-0">{move?.text ?? "開始局面"}</strong>
                    <span>{move?.description ?? "次の手　" + line.notation[0].text}</span>
                    {current === end && line.outcome && <strong className="ml-auto shrink-0">{line.outcome}</strong>}
                </div>
                <nav aria-label="読み筋の手順" className="flex gap-1 overflow-x-auto pb-1">
                    {[null, ...line.notation].map((item, i) => (
                        <button
                            key={i}
                            ref={i === current ? active : null}
                            aria-current={i === current ? "step" : undefined}
                            title={item?.description}
                            onClick={() => seek(i)}
                            className="shrink-0 rounded bg-slate-100 px-2 py-1.5 hover:bg-blue-100
                                aria-[current=step]:bg-blue-800 aria-[current=step]:text-white">
                            {item?.text ?? "開始"}
                        </button>
                    ))}
                </nav>
                <div className="flex justify-center gap-1 sm:gap-2">
                    <button className={control} disabled={!current} onClick={() => seek(0)}>
                        先頭
                    </button>
                    <button className={control} disabled={!current} onClick={() => seek(current - 1)}>
                        前へ
                    </button>
                    <button
                        ref={toggle}
                        className="w-24 rounded bg-blue-800 py-2 font-bold text-white hover:bg-blue-900"
                        onClick={playPause}>
                        {running ? "一時停止" : current === end ? "もう一度" : "再生"}
                    </button>
                    <button className={control} disabled={current === end} onClick={() => seek(current + 1)}>
                        次へ
                    </button>
                    <button className={control} disabled={current === end} onClick={() => seek(end)}>
                        末尾
                    </button>
                </div>
            </div>
        </dialog>
    );
}
