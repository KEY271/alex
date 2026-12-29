import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useDispatch } from "react-redux";
import EvaluationGraph from "./components/EvaluationGraph";
import Board from "./components/board";
import SideMenu from "./components/SideMenu";
import { Allotment } from "allotment";
import "allotment/dist/style.css";
import { Position, Side, sideName, moveName } from "./utils/game";
import { Analysis, Conflict, Game, request } from "./utils/connect";
import { received, searched } from "./utils/slices/position";
import { useSelector } from "./utils/store";

type Result = Analysis & { at: number; side: string };

function exportRecord({ startpos, moves, evaluations }: Game) {
    const search_values = evaluations.map((score) => score.search_value);
    const json = JSON.stringify({ startpos, moves, search_values }, null, 2);
    const url = URL.createObjectURL(new Blob([json], { type: "application/json" }));
    const link = document.createElement("a");
    link.href = url;
    link.download = "alex-" + new Date().toISOString().slice(0, 19).replace(/:/g, "-") + "Z.json";
    link.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
}

function PlayerSelect({ label, value, onChange }: { label: string; value: string; onChange: (value: string) => void }) {
    return (
        <label>
            {label}{" "}
            <select className="border border-slate-400 p-1" value={value} onChange={(e) => onChange(e.target.value)}>
                <option>人</option>
                <option>Alex</option>
            </select>
        </label>
    );
}

function App() {
    const game = useSelector((state) => state.position);
    const dispatch = useDispatch();
    const locked = useRef(false);
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState("");
    const [seconds, setSeconds] = useState("3");
    const [remaining, setRemaining] = useState<number | null>(null);
    const [result, setResult] = useState<Result | null>(null);

    const [black, setBlack] = useState("人");
    const [white, setWhite] = useState("Alex");
    const [playing, setPlaying] = useState(false);
    const search = useRef<AbortController | null>(null);
    const recordFile = useRef<HTMLInputElement>(null);
    const mfen = game?.mfen;
    const position = useMemo(() => (mfen ? new Position(mfen) : null), [mfen]);
    const side = position?.side ?? Side.None;
    const player = side === Side.Black ? black : white;
    const automatic = playing && player === "Alex";
    const valid = Number(seconds) >= 0.1 && Number(seconds) <= 100;

    const run = useCallback(
        async (task: () => Promise<void>) => {
            if (locked.current) return;
            locked.current = true;
            setBusy(true);
            setError("");
            try {
                await task();
            } catch (e) {
                setPlaying(false);
                if (e instanceof DOMException && e.name === "AbortError") return;
                setError(e instanceof Error && !(e instanceof TypeError) ? e.message : "サーバーに接続できません。");
                if (e instanceof Conflict) {
                    setResult(null);
                    try {
                        dispatch(received(await request<Game>("game")));
                    } catch {
                        setError("局面の再取得に失敗しました。");
                    }
                }
            } finally {
                locked.current = false;
                setBusy(false);
            }
        },
        [dispatch]
    );

    const refresh = useCallback(
        () =>
            run(async () => {
                const next = await request<Game>("game");
                setResult(null);
                dispatch(received(next));
            }),
        [run, dispatch]
    );
    useEffect(() => {
        void refresh();
    }, [refresh]);

    const change = useCallback(
        async (endpoint: string, body: object, analysis: Result | null = null) => {
            const next = await request<Game>(endpoint, { ...body, revision: game?.revision });
            dispatch(received(next));
            setResult(analysis);
        },
        [dispatch, game]
    );
    const seek = useCallback(
        (n: number) => {
            if (!playing && game && n >= 0 && n <= game.moves.length && n !== game.current)
                void run(() => change("current", { current: n }));
        },
        [game, change, run, playing]
    );
    const commitMove = useCallback(
        async (move: string, analysis: Result | null) => {
            if (!game) return;
            if (game.current < game.moves.length) {
                if (game.moves[game.current] === move)
                    return change("current", { current: game.current + 1 }, analysis);
                if (!window.confirm(game.current + 1 + " 手目以降の棋譜を削除して指し直しますか？")) {
                    setPlaying(false);
                    return;
                }
            }
            await change("move", { mfen: move }, analysis);
        },
        [game, change]
    );

    useEffect(() => {
        if (!game || playing) return;
        const handle = (e: KeyboardEvent) => {
            if (
                e.target instanceof HTMLInputElement ||
                e.target instanceof HTMLSelectElement ||
                document.querySelector("dialog[open]") ||
                e.metaKey ||
                e.altKey ||
                e.ctrlKey
            )
                return;
            const keys: Record<string, number> = {
                ArrowLeft: game.current - 1,
                ArrowRight: game.current + 1,
                Home: 0,
                End: game.moves.length
            };
            if (e.key in keys) {
                e.preventDefault();
                seek(keys[e.key]);
            }
        };
        window.addEventListener("keydown", handle);
        return () => window.removeEventListener("keydown", handle);
    }, [game, seek, playing]);
    const turn = sideName(side);
    const analyze = useCallback(
        (auto: boolean) =>
            run(async () => {
                if (!game) return;
                const controller = new AbortController();
                search.current = controller;
                const time = Number(seconds);
                const end = performance.now() + time * 1000;
                setResult(null);
                setRemaining(time);
                const id = window.setInterval(() => setRemaining(Math.max(0, (end - performance.now()) / 1000)), 100);
                try {
                    const data = await request<Analysis>(
                        "bestmove",
                        { time, revision: game.revision },
                        controller.signal
                    );
                    if (controller.signal.aborted) return;
                    if (data.mfen === "resign")
                        throw new Error("最善手が得られませんでした。考慮時間を延ばしてください。");
                    const analysis = { ...data, at: game.current, side: turn };
                    dispatch(searched(side === Side.Black ? data.value : -data.value));
                    setResult(analysis);
                    if (auto) {
                        setRemaining(null);
                        await commitMove(data.mfen, analysis);
                    }
                } finally {
                    search.current = null;
                    clearInterval(id);
                    setRemaining(null);
                }
            }),
        [run, game, seconds, turn, side, dispatch, commitMove]
    );

    useEffect(() => {
        if (!playing || busy || !game) return;
        if (!game.legal.length) setPlaying(false);
        else if (automatic) {
            if (game.legal.length === 1 && game.legal[0] === "D") void run(() => commitMove("D", null));
            else void analyze(true);
        }
    }, [playing, busy, game, automatic, run, commitMove, analyze]);

    if (!game || !position)
        return (
            <main className="loading">
                {error || "局面を取得中…"}
                {error && <button onClick={refresh}>再接続</button>}
            </main>
        );
    const reset = () => {
        if (window.confirm("棋譜を消去して初期局面に戻しますか？")) void run(() => change("board", {}));
    };
    const importRecord = (file: File) =>
        run(async () => {
            let record: unknown;
            try {
                record = JSON.parse(await file.text());
            } catch {
                throw new Error("棋譜を読み込めません。JSON ファイルを選択してください。");
            }
            if (window.confirm("現在の棋譜を「" + file.name + "」の内容で置き換えますか？"))
                await change("game", { record });
        });

    const outcome =
        game.repetition ?? (!game.legal.length ? (game.check ? "詰み" : "合法手なし") + "・" + turn + "の負け" : "");
    return (
        <main className="flex h-full flex-col">
            <header
                className="flex flex-wrap items-center gap-x-4 gap-y-1 border-b border-slate-300 bg-white px-3 py-2
                    text-sm">
                <fieldset disabled={playing || busy} className="flex min-w-0 flex-wrap items-center gap-3">
                    <PlayerSelect label="先手" value={black} onChange={setBlack} />
                    <PlayerSelect label="後手" value={white} onChange={setWhite} />
                    <label htmlFor="time">
                        考慮時間{" "}
                        <input
                            id="time"
                            className="w-16 border text-right"
                            type="number"
                            min="0.1"
                            max="100"
                            step="0.1"
                            value={seconds}
                            onChange={(e) => {
                                setSeconds(e.target.value);
                                setResult(null);
                            }}
                        />
                        秒
                    </label>
                </fieldset>
                <button
                    className="rounded bg-blue-800 px-3 py-1.5 text-white enabled:hover:bg-blue-900
                        disabled:bg-slate-400"
                    disabled={playing ? busy && remaining === null : busy || !valid || !!outcome}
                    onClick={() => {
                        if (playing) search.current?.abort();
                        setError("");
                        setResult(null);
                        setPlaying(!playing);
                    }}>
                    {playing ? "対局中断" : "対局開始"}
                </button>
                <span role="status" className="tabular-nums">
                    {outcome || (playing ? turn + "番（" + player + "）" : "検討モード")}
                    {remaining !== null && " 探索中… 残り " + remaining.toFixed(1) + " 秒"}
                </span>
                {!valid && <span role="alert">考慮時間は 0.1〜100 秒で指定してください。</span>}
                <div className="ml-auto flex gap-2">
                    <input
                        hidden
                        ref={recordFile}
                        type="file"
                        accept=".json,application/json"
                        onChange={(event) => {
                            const file = event.target.files?.[0];
                            event.target.value = "";
                            if (file) void importRecord(file);
                        }}
                    />
                    <button
                        className="rounded border border-slate-400 px-2 py-1 enabled:hover:bg-slate-100
                            disabled:text-gray-400"
                        disabled={playing || busy}
                        onClick={() => recordFile.current?.click()}>
                        棋譜をインポート
                    </button>
                    <button
                        className="rounded border border-slate-400 px-2 py-1 hover:bg-slate-100"
                        onClick={() => exportRecord(game)}>
                        棋譜をエクスポート
                    </button>
                </div>
            </header>
            <fieldset disabled={busy} aria-busy={busy} className="min-h-0 min-w-0 flex-1">
                <Allotment vertical defaultSizes={[3, 1]}>
                    <div className="flex h-full gap-y-2 overflow-auto p-2 max-[800px]:flex-col">
                        <Board
                            disabled={automatic || !!outcome}
                            key={game.revision + "-" + playing}
                            game={game}
                            position={position}
                            play={(move) => run(() => commitMove(move, null))}
                            flipped={playing && black === "Alex" && white === "人"}
                        />
                        <SideMenu
                            playing={playing}
                            game={game}
                            seek={seek}
                            valid={valid}
                            reset={reset}
                            analyze={() => analyze(false)}
                        />
                    </div>
                    <div
                        className="grid h-full grid-cols-2 gap-3 overflow-auto bg-white p-2 max-[800px]:grid-cols-1
                            max-[800px]:grid-rows-[9rem_auto]">
                        <EvaluationGraph game={game} seek={seek} disabled={playing || busy} />
                        <div className="min-h-24 min-w-0 overflow-auto">
                            <div
                                className="h-full w-full overflow-y-auto border border-slate-300 p-1"
                                aria-live="polite">
                                {error && (
                                    <div role="alert">
                                        {error}{" "}
                                        <button className="border border-black bg-gray-200 px-2" onClick={refresh}>
                                            再取得
                                        </button>
                                    </div>
                                )}

                                {remaining !== null && "探索中…"}
                                {!result &&
                                    !error &&
                                    remaining === null &&
                                    (playing
                                        ? turn + "の手を待っています。"
                                        : "「解析する」で現在の局面の評価値と読み筋を表示します。")}
                                {result && (
                                    <>
                                        <div>
                                            {result.at ? result.at + " 手目の局面" : "開始局面"} ・ {result.side}視点
                                        </div>
                                        <div
                                            className="flex flex-wrap gap-x-4 bg-slate-50 px-2 py-1 text-sm tabular-nums">
                                            <span>評価値 {result.value}</span>
                                            <span title="完了した深さ / 静止探索を含むその反復の最大手数">
                                                深さ {result.depth} / {result.seldepth}
                                            </span>
                                            <span>探索時間 {(result.elapsed_ms / 1000).toFixed(2)} 秒</span>
                                            <span>探索局面数 {result.nodes.toLocaleString("ja-JP")}</span>
                                            <span title="1秒あたりの探索局面数">
                                                NPS {result.nps.toLocaleString("ja-JP")}
                                            </span>
                                            <span>ハッシュ使用率 {(result.hashfull / 10).toFixed(1)}%</span>
                                        </div>
                                        <div className="pv">{[result.mfen, ...result.pv].map(moveName).join(" ")}</div>
                                    </>
                                )}
                            </div>
                        </div>
                    </div>
                </Allotment>
            </fieldset>
        </main>
    );
}
export default App;
