from __future__ import annotations

from pathlib import Path

from reportlab.lib import colors
from reportlab.lib.enums import TA_LEFT
from reportlab.lib.pagesizes import letter
from reportlab.lib.styles import ParagraphStyle, getSampleStyleSheet
from reportlab.lib.units import inch
from reportlab.pdfbase import pdfmetrics
from reportlab.pdfbase.cidfonts import UnicodeCIDFont
from reportlab.platypus import (
    KeepTogether,
    PageBreak,
    Paragraph,
    SimpleDocTemplate,
    Spacer,
    Table,
    TableStyle,
)


OUT_PDF = Path("docs/silverturn_inversion_workflow_beginner.pdf")

FONT = "HeiseiKakuGo-W5"
FONT_MINCHO = "HeiseiMin-W3"
INK = colors.HexColor("#1F2937")
MUTED = colors.HexColor("#4B5563")
BLUE = colors.HexColor("#2E74B5")
DARK_BLUE = colors.HexColor("#1F4D78")
LIGHT_BLUE = colors.HexColor("#E8EEF5")
LIGHT_GRAY = colors.HexColor("#F4F6F9")
GREEN = colors.HexColor("#E8F4EE")
GOLD = colors.HexColor("#FFF4D8")
BORDER = colors.HexColor("#DADCE0")


def register_fonts() -> None:
    pdfmetrics.registerFont(UnicodeCIDFont(FONT))
    pdfmetrics.registerFont(UnicodeCIDFont(FONT_MINCHO))


def styles() -> dict[str, ParagraphStyle]:
    base = getSampleStyleSheet()
    return {
        "title": ParagraphStyle(
            "title",
            parent=base["Title"],
            fontName=FONT,
            fontSize=23,
            leading=30,
            textColor=colors.HexColor("#0B2545"),
            alignment=TA_LEFT,
            spaceAfter=8,
            wordWrap="CJK",
        ),
        "subtitle": ParagraphStyle(
            "subtitle",
            parent=base["BodyText"],
            fontName=FONT,
            fontSize=10.5,
            leading=15,
            textColor=MUTED,
            spaceAfter=12,
            wordWrap="CJK",
        ),
        "h1": ParagraphStyle(
            "h1",
            parent=base["Heading1"],
            fontName=FONT,
            fontSize=15,
            leading=20,
            textColor=BLUE,
            spaceBefore=14,
            spaceAfter=8,
            wordWrap="CJK",
        ),
        "h2": ParagraphStyle(
            "h2",
            parent=base["Heading2"],
            fontName=FONT,
            fontSize=12,
            leading=16,
            textColor=DARK_BLUE,
            spaceBefore=10,
            spaceAfter=5,
            wordWrap="CJK",
        ),
        "body": ParagraphStyle(
            "body",
            parent=base["BodyText"],
            fontName=FONT,
            fontSize=9.8,
            leading=14.2,
            textColor=INK,
            spaceAfter=6,
            wordWrap="CJK",
        ),
        "small": ParagraphStyle(
            "small",
            parent=base["BodyText"],
            fontName=FONT,
            fontSize=8.4,
            leading=12.2,
            textColor=INK,
            wordWrap="CJK",
        ),
        "cell": ParagraphStyle(
            "cell",
            parent=base["BodyText"],
            fontName=FONT,
            fontSize=8.2,
            leading=11.6,
            textColor=INK,
            wordWrap="CJK",
        ),
        "cell_head": ParagraphStyle(
            "cell_head",
            parent=base["BodyText"],
            fontName=FONT,
            fontSize=8.4,
            leading=11.8,
            textColor=DARK_BLUE,
            wordWrap="CJK",
        ),
        "formula": ParagraphStyle(
            "formula",
            parent=base["BodyText"],
            fontName=FONT_MINCHO,
            fontSize=9.0,
            leading=13,
            textColor=colors.HexColor("#111827"),
            leftIndent=8,
            rightIndent=8,
            spaceBefore=4,
            spaceAfter=6,
            wordWrap="CJK",
        ),
    }


def p(text: str, style: ParagraphStyle) -> Paragraph:
    return Paragraph(text.replace("\n", "<br/>"), style)


def bullet(text: str, style: ParagraphStyle) -> Paragraph:
    return Paragraph(f"・{text}", style)


def heading(text: str, style: ParagraphStyle) -> list:
    return [Paragraph(text, style), Spacer(1, 2)]


def callout(title: str, body: str, st: dict[str, ParagraphStyle], fill=LIGHT_GRAY) -> Table:
    table = Table(
        [[p(f"<b>{title}</b><br/>{body}", st["small"])]],
        colWidths=[6.25 * inch],
        hAlign="LEFT",
    )
    table.setStyle(
        TableStyle(
            [
                ("BACKGROUND", (0, 0), (-1, -1), fill),
                ("BOX", (0, 0), (-1, -1), 0.5, BORDER),
                ("LEFTPADDING", (0, 0), (-1, -1), 8),
                ("RIGHTPADDING", (0, 0), (-1, -1), 8),
                ("TOPPADDING", (0, 0), (-1, -1), 6),
                ("BOTTOMPADDING", (0, 0), (-1, -1), 6),
            ]
        )
    )
    return table


def data_table(headers: list[str], rows: list[list[str]], widths: list[float], st: dict[str, ParagraphStyle]) -> Table:
    data = [[p(f"<b>{h}</b>", st["cell_head"]) for h in headers]]
    for row in rows:
        data.append([p(cell, st["cell"]) for cell in row])
    table = Table(data, colWidths=[width * inch for width in widths], repeatRows=1, hAlign="LEFT")
    table.setStyle(
        TableStyle(
            [
                ("BACKGROUND", (0, 0), (-1, 0), LIGHT_BLUE),
                ("GRID", (0, 0), (-1, -1), 0.35, BORDER),
                ("VALIGN", (0, 0), (-1, -1), "TOP"),
                ("LEFTPADDING", (0, 0), (-1, -1), 5),
                ("RIGHTPADDING", (0, 0), (-1, -1), 5),
                ("TOPPADDING", (0, 0), (-1, -1), 5),
                ("BOTTOMPADDING", (0, 0), (-1, -1), 5),
            ]
        )
    )
    return table


def flow_table(st: dict[str, ParagraphStyle]) -> Table:
    steps = [
        ("1", "読み込み", "sourcePreviewだけ作る"),
        ("2", "範囲とベース", "像領域と未露光ベースを指定"),
        ("3", "反転実行", "RollProfile + EditRecipeで処理"),
        ("4", "処理済み表示", "processedPreviewをキャッシュ"),
        ("5", "書き出し", "元RAWから再計算"),
    ]
    row = []
    for num, title, body in steps:
        row.append(p(f"<b>{num}</b><br/><b>{title}</b><br/><font color='#4B5563'>{body}</font>", st["cell"]))
    table = Table([row], colWidths=[1.25 * inch] * 5, hAlign="LEFT")
    table.setStyle(
        TableStyle(
            [
                ("BACKGROUND", (0, 0), (-1, -1), colors.HexColor("#F6FAFE")),
                ("GRID", (0, 0), (-1, -1), 0.45, colors.HexColor("#B9C7D8")),
                ("VALIGN", (0, 0), (-1, -1), "MIDDLE"),
                ("ALIGN", (0, 0), (-1, -1), "CENTER"),
                ("LEFTPADDING", (0, 0), (-1, -1), 5),
                ("RIGHTPADDING", (0, 0), (-1, -1), 5),
                ("TOPPADDING", (0, 0), (-1, -1), 7),
                ("BOTTOMPADDING", (0, 0), (-1, -1), 7),
            ]
        )
    )
    return table


def on_page(canvas, doc) -> None:
    canvas.saveState()
    canvas.setFont(FONT, 8)
    canvas.setFillColor(MUTED)
    canvas.drawRightString(7.5 * inch, 0.45 * inch, f"SilverTurn inversion workflow guide / {doc.page}")
    canvas.restoreState()


def build_story() -> list:
    st = styles()
    story: list = []
    story.append(p("SilverTurn 反転処理ワークフロー入門", st["title"]))
    story.append(
        p(
            "RAW読み込みからプレビュー、フィルムベースWB、濃度ベース反転 v2、書き出しまでを初心者向けに整理した説明資料（2026-06-08時点）",
            st["subtitle"],
        )
    )
    story.append(
        callout(
            "この資料の前提",
            "SilverTurnは、読み込みと反転処理を分けています。写真を開いただけでは反転や補正は実行されず、反転ボタンを押した後に processedPreview が作られます。",
            st,
            GREEN,
        )
    )
    story.append(Spacer(1, 10))

    story += heading("1. 全体像", st["h1"])
    story.append(
        p(
            "SilverTurnの反転処理は、単純に画像を読み込んで色を反転するだけではありません。RAWの状態、フィルムベース、像領域、プレビュー解像度、GPU/CPUの処理経路を分けて扱います。",
            st["body"],
        )
    )
    story.append(flow_table(st))
    story.append(Spacer(1, 8))
    story.append(
        data_table(
            ["概念", "意味", "初心者向けの言い換え"],
            [
                ["sourceImage", "読み込んだだけの元画像。反転や編集を混ぜない。", "ネガの原本"],
                ["sourcePreview", "sourceImageから作る軽い表示用画像。", "まず画面にすぐ出す下見"],
                ["processedPreview", "反転ボタン後に作る処理済みプレビュー。", "ポジ化した下見"],
                ["Export replay", "書き出し時に元ソースを再openして処理を再実行する。", "本番出力は原本から作り直す"],
            ],
            [1.25, 3.05, 1.95],
            st,
        )
    )

    story += heading("2. 読み込み時にやること", st["h1"])
    story.append(
        p(
            "ファイルまたはフォルダを開くと、最初に行うのは「反転」ではなく「確認とプレビュー作成」です。ここで素早く表示するためにプロキシが使われます。",
            st["body"],
        )
    )
    for item in [
        "拡張子とメタデータを確認し、RAW / TIFF / JPEG / PNG / FFF などの形式を判定します。",
        "RAWでは可能ならBayerセンサー情報から軽いプロキシを作ります。D3D12が使える環境では、このプロキシ生成をGPUに渡せます。",
        "sourcePreviewでは、反転、フィルムベース除去、編集スライダー、LUT補正を混ぜません。",
        "フォルダ内の他画像はバックグラウンドで先読みしますが、現在画像の表示を優先します。",
    ]:
        story.append(bullet(item, st["body"]))
    story.append(callout("重要", "読み込み直後に色が変わったように見える場合は、反転処理ではなく、RAWデコード、カメラWB、カメラ行列、表示変換、またはプロキシ生成の問題として切り分けます。", st, GOLD))

    story += heading("3. 反転前の準備: 像領域とフィルムベース", st["h1"])
    story.append(
        p(
            "カラーネガでは、写真部分だけでなくフィルムの未露光ベース色も重要です。SilverTurnでは、この情報を RollProfile に入れて反転モデルへ渡します。",
            st["body"],
        )
    )
    story.append(
        data_table(
            ["操作", "何を測っているか", "処理への影響"],
            [
                ["像領域指定", "写真として扱う範囲", "濃度レンジや統計をこの範囲から取る"],
                ["WB取得", "未露光フィルムベースのRGB", "ネガ特有のオレンジ/ベース色を正規化する"],
                ["ベース領域指定", "診断用の未露光領域", "自動推定の確認やログに使う"],
            ],
            [1.25, 2.2, 2.8],
            st,
        )
    )
    story.append(
        p(
            "密度反転パネルのWB取得は「編集WB」ではなく「フィルムベース測定」です。ここで得た値をTemp/Tintにも同時適用すると、同じベース色を二重に補正して青やシアンに寄る可能性があるため、編集WBは動かしません。",
            st["body"],
        )
    )

    story.append(PageBreak())
    story += heading("4. 反転ボタンを押した後", st["h1"])
    story.append(
        p(
            "反転ボタンを押すと、SilverTurnは現在の RollProfile と EditRecipe を固定したスナップショットとしてバックエンドに渡します。UIは画像処理を直接持たず、backend eventを受け取って表示を更新します。",
            st["body"],
        )
    )
    for step in [
        "まず現在選択中の画像を最優先で processedPreview にします。",
        "その後、読み込まれているセット全体を順番に処理し、処理済みミニプレビューをキャッシュします。",
        "既に処理済みキャッシュがある画像へ戻る場合は、再反転せずにキャッシュを表示します。",
        "設定が変わった場合だけ、影響を受ける processedPreview を無効化して再生成します。",
    ]:
        story.append(bullet(step, st["body"]))
    story.append(
        data_table(
            ["状態", "ユーザーから見える動き", "内部で起きていること"],
            [
                ["ProcessingLoadedSet", "反転中の進捗表示", "現在画像から順にloaded setを処理"],
                ["ProcessedReady", "処理済み画像を切替可能", "processedPreview cacheを利用"],
                ["EditingCurrentImage", "選択中画像だけ編集反映", "EditRecipeを現在画像にだけ適用"],
                ["ApplyingCurrentEditToAll", "全てに適用の進捗表示", "同じ編集を全画像へ順次再処理"],
            ],
            [1.75, 2.1, 2.4],
            st,
        )
    )

    story += heading("5. 画像の中で行われる主な計算", st["h1"])
    story.append(
        data_table(
            ["順番", "ステージ", "説明"],
            [
                ["1", "RAW/TIFF/raster decode", "元データを読み、ImageBufferへ変換する"],
                ["2", "sensor normalization", "black level / white levelを扱いやすい範囲に正規化する"],
                ["3", "capture WB", "カメラ/RAW由来のホワイトバランスを適用する"],
                ["4", "camera transform", "カメラ色空間から作業色空間へ変換する"],
                ["5", "roll normalization", "RollProfileのベース情報を使う"],
                ["6", "negative inversion", "ネガ濃度をポジ側の明るさ・色へ変換する"],
                ["7", "auto exposure / range", "像領域内の統計から見やすいレンジを作る"],
                ["8", "EditRecipe", "露出、Temp/Tint、コントラスト、クロップなどを適用する"],
                ["9", "display/output transform", "画面や書き出し形式に合うsRGB等へ変換する"],
                ["10", "cache / tile / encode", "プレビューはキャッシュ、書き出しはファイル保存する"],
            ],
            [0.5, 1.75, 4.0],
            st,
        )
    )

    story += heading("6. 反転コア: 濃度ベース反転 v2", st["h1"])
    story.append(
        p(
            "現在の主処理は、単純な 1.0 - RGB ではありません。フィルムを通ってきた光を「透過率」として見て、それを写真フィルムの考え方に近い「光学濃度」に変換してから、ポジ画像の階調へ写像します。",
            st["body"],
        )
    )
    story.append(callout("初心者向けの直感", "ネガ上で濃い部分は、元のシーンでは明るかった部分です。そこで SilverTurn は、まずネガの濃さ D を計算し、濃いほどポジで明るくなるように並べ替えます。", st, GREEN))
    story.append(
        data_table(
            ["段階", "式 / 処理", "意味"],
            [
                ["入力", "linear RGB", "RAW/TIFFなどから得た線形RGB。8bit画像として途中処理しない。"],
                ["黒レベル", "signal = input - black", "現状は多くの経路で black=[0,0,0]。将来RAW metadata接続を強化する。"],
                ["フィルムベース", "base_signal = base_rgb - black", "WB取得でクリックした未露光フィルムベースを基準にする。"],
                ["相対透過率", "T = signal / base_signal", "未露光ベースに近い部分は T が約1。濃いネガ部分は T が小さい。"],
                ["光学濃度", "D = -log10(T)", "Tが小さいほどDは大きい。ネガの濃さを数値化する段階。"],
                ["濃度レンジ", "Dの0.5% / 99.5%など", "像領域だけを使い、RGBチャンネル別に黒点/白点を決める。"],
                ["ポジ化", "P = (D - blackD) / (whiteD - blackD)", "ここでポジの明暗に並べ替える。最後に 1.0 - P はしない。"],
                ["仕上げ", "contrast / exposure / clamp", "0.5中心のコントラスト、露光微調整、最後の0..1 clamp。"],
                ["描画", "noise -> tone -> saturation -> gamut -> sRGB", "色ノイズを軽く抑え、表示/保存できる画像へ変換する。"],
            ],
            [1.05, 2.0, 3.2],
            st,
        )
    )

    story.append(PageBreak())
    story += heading("7. 診断モード", st["h1"])
    story.append(
        p(
            "診断モードは、どの段階で破綻しているかを見るためのものです。通常仕上げには Density を使い、問題の切り分けで他のモードを見ます。",
            st["body"],
        )
    )
    story.append(
        data_table(
            ["モード", "役割", "初心者向けの見方"],
            [
                ["Density", "本番に近い主処理", "通常はこれを見る"],
                ["Monochrome", "Dの明暗だけを見る", "色ではなく濃度の順序が正しいか確認"],
                ["RawNormalized", "反転前の入力を見る", "RAW/デコード確認"],
                ["Transmittance", "Tを表示", "フィルムベースが白寄りなら基準が合っている"],
                ["DensityPreview", "Dを表示", "未露光ベースが黒寄りなら濃度計算が自然"],
                ["ClipWarning", "白飛び/黒つぶれ/invalidを見る", "計算破綻の場所を探す"],
                ["Simple", "1.0 - RGBだけ", "反転モデルではなく表示診断用"],
            ],
            [1.35, 2.2, 2.7],
            st,
        )
    )

    story += heading("8. ノイズ低減と表示仕上げ", st["h1"])
    story.append(
        data_table(
            ["段階", "何をするか", "注意点"],
            [
                ["P_linear", "濃度写像後の線形RGB", "ここが反転コアの主成果物"],
                ["film noise reduction", "輝度を守りながら主に色差ノイズを抑える", "既定は chroma_light"],
                ["tone curve", "輝度Yにだけトーンをかける", "色相を崩しにくくするためRGB比を保つ"],
                ["saturation", "輝度Yの周りで彩度調整", "既定standardは少し彩度を足す"],
                ["gamut mapping", "範囲外の色を収める", "既定は desaturate_to_fit"],
                ["sRGB output", "画面やJPEG/PNG向けに変換", "Linear Rec.2020からlinear sRGBを経由してsRGB化"],
            ],
            [1.45, 2.55, 2.25],
            st,
        )
    )

    story += heading("9. プレビューと書き出しは目的が違う", st["h1"])
    story.append(
        data_table(
            ["項目", "プレビュー", "書き出し"],
            [
                ["目的", "操作にすぐ反応する", "最終画像を正確に保存する"],
                ["入力", "source proxy / processed proxy", "元RAW/TIFFを再open"],
                ["解像度", "Auto / 540p / 720p / 1080p / 1440p / Original", "Low / Medium / High / Original"],
                ["キャッシュ", "積極的に使う", "最終出力にはproxy cacheを使わない"],
                ["GPU", "RAW proxyや表示変換、反転の一部に使う", "反転・出力変換に使える場合だけ使う"],
                ["速度優先度", "高い", "正確性と指定解像度が優先"],
            ],
            [1.1, 2.55, 2.6],
            st,
        )
    )
    story.append(callout("なぜ書き出しでプロキシを使わないのか", "プロキシは画面表示を速くするための縮小データです。最終出力に使うと、元RAWの解像度やディテールを失うため、書き出しでは必ず元ソースから再計算します。", st, GREEN))

    story.append(PageBreak())
    story += heading("10. GPUはどこで使われるか", st["h1"])
    story.append(
        p(
            "Windowsでは本番処理の主軸はD3D12です。CUDAは自己診断や一部の実験的な経路に関わりますが、すべての処理がCUDAになるわけではありません。",
            st["body"],
        )
    )
    story.append(
        data_table(
            ["処理", "主な担当", "補足"],
            [
                ["RAW decode / LibRaw", "CPU", "RAWを読む入口はCPUライブラリが中心"],
                ["Bayer RAW proxy", "D3D12またはCPU", "対応RAWならGPU proxyで高速化できる"],
                ["display/output sRGB", "D3D12またはCPU", "画面表示や出力変換の後段"],
                ["density inversion", "D3D12 / CUDA実験 / CPU", "設定と対応範囲によってfallbackする"],
                ["JPEG/PNG/TIFF encode", "CPU", "ファイル形式への保存はCPU中心"],
            ],
            [1.65, 1.8, 2.8],
            st,
        )
    )

    story += heading("11. 色がおかしい時の切り分け", st["h1"])
    story.append(
        data_table(
            ["症状", "まず疑う場所", "確認ポイント"],
            [
                ["反転前から色が変", "RAW decode / RGB順 / camera transform", "CPU source previewとGPU identityを比較"],
                ["反転後だけ青い", "film-base WB / base ROI / 二重補正", "未露光ベースを正しくサンプルしているか"],
                ["余白だけピンク", "non-image margin policy / 像領域", "像領域外を統計に混ぜていないか"],
                ["画像切替で再処理", "processedPreview cache", "cache keyにproxy/recipe/roll profileが入っているか"],
                ["書き出しが小さい", "ExportResolution / export decode", "Low/Medium/High/Originalの指定を確認"],
            ],
            [1.45, 2.15, 2.65],
            st,
        )
    )

    story += heading("12. 現時点の制限", st["h1"])
    for item in [
        "現行の region_color_negative_v0_1 は、RAW CFA平面ではなく、demosaic後の f32 RGB に対する濃度ベース近似です。",
        "RAW metadata由来のblack / white levelを反転設定へ完全自動接続する作業は、まだ強化余地があります。",
        "FFF / DNGなどの難しいRAW差分は、LibRawとフォールバック経路の対応範囲に依存します。",
        "プレビューと書き出しは同じ意味の処理を共有しますが、プレビューは空間的に縮小されたproxyなので完全な画素一致を保証するものではありません。",
        "ICCのバイナリ埋め込みは未実装で、現状は色メタデータをsidecar JSONとして記録する方針です。",
    ]:
        story.append(bullet(item, st["body"]))

    story += heading("13. 用語集", st["h1"])
    story.append(
        data_table(
            ["用語", "説明"],
            [
                ["RollProfile", "ロールやフィルムに共通する反転条件。像領域、フィルムベース、余白扱いなどを持つ。"],
                ["EditRecipe", "非破壊編集の設定。露出、Temp/Tint、コントラスト、クロップなど。"],
                ["Proxy", "高速表示のために縮小・簡略化した画像。最終書き出しには使わない。"],
                ["Render DAG", "どの処理段階を再利用し、どこから再計算するかを管理する処理グラフ。"],
                ["Fallback", "GPUなどの高速経路が使えない時にCPUなどの安全経路へ切り替えること。"],
                ["Export replay", "書き出し時に元ソースから同じ反転・編集を再実行すること。"],
            ],
            [1.35, 4.9],
            st,
        )
    )

    story += heading("14. 覚えておくべき3つのルール", st["h1"])
    story.append(callout("Rule 1", "読み込み時はsourcePreviewだけ。反転や編集は混ぜない。", st, LIGHT_BLUE))
    story.append(Spacer(1, 5))
    story.append(callout("Rule 2", "反転ボタン後にprocessedPreviewを作る。キャッシュ済みなら再処理しない。", st, LIGHT_BLUE))
    story.append(Spacer(1, 5))
    story.append(callout("Rule 3", "書き出しは必ず元ソースから再計算する。プレビュー用プロキシを最終出力に使わない。", st, LIGHT_BLUE))

    story += heading("15. 参照した現行実装と資料", st["h1"])
    for item in [
        "crates/silverturn-core/src/color/neutral_negative.rs: 濃度ベース反転、ノイズ低減、表示仕上げ、診断モード",
        "crates/silverturn-core/src/render/engine.rs: preview / export replay / cache / GPU fallback",
        "crates/silverturn-core/src/render/types.rs: SourceAsset, RawMeta, RollProfile, EditRecipe, CacheKey",
        "docs/current_color_inversion_algorithm.md: region_color_negative_v0_1 の仕様メモ",
        "docs/raw_render_pipeline.md: RAW import, proxy, render DAG, export replay の設計メモ",
    ]:
        story.append(bullet(item, st["body"]))

    return story


def main() -> None:
    register_fonts()
    OUT_PDF.parent.mkdir(parents=True, exist_ok=True)
    doc = SimpleDocTemplate(
        str(OUT_PDF),
        pagesize=letter,
        rightMargin=0.75 * inch,
        leftMargin=0.75 * inch,
        topMargin=0.75 * inch,
        bottomMargin=0.72 * inch,
        title="SilverTurn 反転処理ワークフロー入門",
        author="OpenAI Codex",
    )
    doc.build(build_story(), onFirstPage=on_page, onLaterPages=on_page)
    print(OUT_PDF)


if __name__ == "__main__":
    main()
