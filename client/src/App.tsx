import { useCallback, useEffect, useRef, useState } from "react";
import { useDispatch } from "react-redux";
import Board from "./components/board";
import SideMenu, { Result } from "./components/SideMenu";
import { Allotment } from "allotment";
import "allotment/dist/style.css";
import { Position, sideName, moveName } from "./utils/game";
import { Analysis, Conflict, Game, request } from "./utils/connect";
import { received } from "./utils/slices/position";
import { useSelector } from "./utils/store";

function App() {
    const game = useSelector((state) => state.position);
    const dispatch = useDispatch();
    const locked = useRef(false);
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState("");
    const [seconds, setSeconds] = useState("3");
    const [remaining, setRemaining] = useState<number | null>(null);
    const [result, setResult] = useState<Result | null>(null);

    const run = useCallback(
        async (task: () => Promise<void>) => {
            if (locked.current) return;
            locked.current = true;
            setBusy(true);
            setError("");
            try {
                await task();
            } catch (e) {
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
            if (game && n >= 0 && n <= game.moves.length && n !== game.current)
                void run(() => change("current", { current: n }));
        },
        [game, change, run]
    );
    async function commitMove(move: string, analysis: Result | null) {
        if (!game) return;
        if (game.current < game.moves.length) {
            if (game.moves[game.current] === move) return change("current", { current: game.current + 1 }, analysis);
            if (!window.confirm(game.current + 1 + " 手目以降の棋譜を削除して指し直しますか？")) return;
        }
        await change("move", { mfen: move }, analysis);
    }
    const play = (move: string, analysis: Result | null = null) => run(() => commitMove(move, analysis));

    useEffect(() => {
        if (!game) return;
        const handle = (e: KeyboardEvent) => {
            if (
                e.target instanceof HTMLInputElement ||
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
    }, [game, seek]);
    if (!game)
        return (
            <main className="loading">
                {error || "局面を取得中…"}
                {error && <button onClick={refresh}>再接続</button>}
            </main>
        );
    const position = new Position(game.mfen);
    const turn = sideName(position.side);
    const analyze = (auto: boolean) =>
        run(async () => {
            const time = Number(seconds);
            const end = performance.now() + time * 1000;
            setResult(null);
            setRemaining(time);
            const id = window.setInterval(() => setRemaining(Math.max(0, (end - performance.now()) / 1000)), 100);
            try {
                const data = await request<Analysis>("bestmove", { time, revision: game.revision });
                if (data.mfen === "resign") throw new Error("最善手が得られませんでした。考慮時間を延ばしてください。");
                const analysis = { ...data, at: game.current, side: turn };
                setResult(analysis);
                if (auto) await commitMove(data.mfen, analysis);
            } finally {
                clearInterval(id);
                setRemaining(null);
            }
        });

    const reset = () => {
        if (window.confirm("棋譜を消去して初期局面に戻しますか？")) void run(() => change("board", {}));
    };

    const valid = Number(seconds) >= 0.1 && Number(seconds) <= 100;
    return (
        <fieldset disabled={busy} aria-busy={busy} className="h-full min-w-0">
            <Allotment vertical defaultSizes={[3, 1]}>
                <div className="flex h-full gap-y-2 overflow-auto p-2 max-[800px]:flex-col">
                    <Board key={game.revision} game={game} position={position} play={play} />
                    <SideMenu
                        game={game}
                        seek={seek}
                        valid={valid}
                        reset={reset}
                        analyze={analyze}
                        result={result}
                        play={(move) => play(move, result)}
                    />
                </div>
                <div className="flex h-full gap-2 overflow-auto bg-white p-2">
                    <div className="flex shrink-0 flex-col">
                        <label htmlFor="time">考慮時間(秒)</label>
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
                        {remaining !== null && <div>残り {remaining.toFixed(1)} 秒</div>}
                    </div>
                    <div className="h-full min-w-0 grow">
                        <div className="h-full w-full overflow-y-scroll border border-black" aria-live="polite">
                            {error && (
                                <div role="alert">
                                    {error}{" "}
                                    <button className="border border-black bg-gray-200 px-2" onClick={refresh}>
                                        再取得
                                    </button>
                                </div>
                            )}
                            {!valid && <div role="alert">考慮時間は 0.1〜100 秒で指定してください。</div>}
                            {remaining !== null
                                ? "探索中…"
                                : result && (
                                      <>
                                          <div>
                                              {result.at ? result.at + " 手目の局面" : "開始局面"} ・ {result.side}視点
                                          </div>
                                          <div
                                              className="flex flex-wrap gap-x-4 bg-slate-50 px-2 py-1 text-sm
                                                tabular-nums">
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
                                          <div className="pv">
                                              {[result.mfen, ...result.pv].map(moveName).join(" ")}
                                          </div>
                                      </>
                                  )}
                        </div>
                    </div>
                </div>
            </Allotment>
        </fieldset>
    );
}
export default App;
