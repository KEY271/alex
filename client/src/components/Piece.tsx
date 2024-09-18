import { PieceType } from "../utils/game";

function piecename(pt: PieceType): string {
    switch (pt) {
        case PieceType.None:
            return "";
        case PieceType.Light:
            return "歩";
        case PieceType.Heavy:
            return "重";
        case PieceType.King:
            return "王";
        case PieceType.Prince:
            return "子";
        case PieceType.General:
            return "将";
        case PieceType.Knight:
            return "騎";
        case PieceType.Arrow:
            return "矢";
        case PieceType.Archer0:
            return "弓";
        case PieceType.Archer1:
            return "弓1";
        case PieceType.Archer2:
            return "弓2";
    }
}

type PieceProps = {
    pt: PieceType;
    demise: number;
};

function Piece(props: PieceProps) {
    const { pt, demise } = props;
    const name = piecename(pt);
    const crown =
        (pt == PieceType.King && demise % 2 == 0) || (pt == PieceType.Prince && demise % 2 == 1) ? (
            <div className="absolute left-0 top-0 h-[30%] w-full px-1 pt-1">
                <div
                    className="h-full w-full bg-black
                        [clip-path:polygon(0_100%,0_0,25%_30%,50%_0,75%_30%,100%_0,100%_100%)]">
                    <div
                        className="h-full w-full bg-yellow-400
                            [clip-path:polygon(2px_calc(100%-2px),2px_3px,25%_calc(30%+2px),50%_2px,75%_calc(30%+2px),calc(100%-2px)_3px,calc(100%-2px)_calc(100%-2px))]"></div>
                </div>
            </div>
        ) : (
            <></>
        );
    return (
        <div className="relative h-full w-full p-1">
            <div className="h-full w-full bg-black p-[2px] [clip-path:polygon(50%_0,90%_15%,100%_100%,0_100%,10%_15%)]">
                <div
                    className="flex h-full w-full items-center justify-center bg-[burlywood] pt-1 text-2xl
                        [clip-path:polygon(50%_0,90%_15%,100%_100%,0_100%,10%_15%)]">
                    <svg viewBox="0 0 30 30">
                        <text x="50%" y="60%" dominantBaseline="middle" textAnchor="middle" fontSize="18">
                            {name}
                        </text>
                    </svg>
                </div>
            </div>
            {crown}
        </div>
    );
}

export default Piece;
