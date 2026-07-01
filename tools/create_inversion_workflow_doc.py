from pathlib import Path

from docx import Document
from docx.enum.section import WD_SECTION
from docx.enum.table import WD_CELL_VERTICAL_ALIGNMENT, WD_TABLE_ALIGNMENT
from docx.enum.text import WD_ALIGN_PARAGRAPH
from docx.oxml import OxmlElement
from docx.oxml.ns import qn
from docx.shared import Inches, Pt, RGBColor


OUT_DOCX = Path("docs/silverturn_inversion_workflow_beginner.docx")


BLUE = "2E74B5"
DARK_BLUE = "1F4D78"
INK = "1F2937"
MUTED = "4B5563"
LIGHT_BLUE = "E8EEF5"
LIGHT_GRAY = "F4F6F9"
GREEN = "E8F4EE"
GOLD = "FFF4D8"


def set_run_font(run, size=None, bold=False, color=None):
    run.font.name = "Calibri"
    run._element.rPr.rFonts.set(qn("w:eastAsia"), "Yu Gothic")
    if size is not None:
        run.font.size = Pt(size)
    run.font.bold = bold
    if color is not None:
        run.font.color.rgb = RGBColor.from_string(color)


def set_paragraph_style(paragraph, before=0, after=6, line=1.25):
    fmt = paragraph.paragraph_format
    fmt.space_before = Pt(before)
    fmt.space_after = Pt(after)
    fmt.line_spacing = line


def add_para(doc, text="", style=None, size=11, bold=False, color=INK, after=6):
    p = doc.add_paragraph(style=style)
    set_paragraph_style(p, after=after)
    if text:
        run = p.add_run(text)
        set_run_font(run, size=size, bold=bold, color=color)
    return p


def add_heading(doc, text, level=1):
    p = doc.add_paragraph()
    if level == 1:
        set_paragraph_style(p, before=18, after=10)
        size, color = 16, BLUE
    elif level == 2:
        set_paragraph_style(p, before=14, after=7)
        size, color = 13, BLUE
    else:
        set_paragraph_style(p, before=10, after=5)
        size, color = 12, DARK_BLUE
    run = p.add_run(text)
    set_run_font(run, size=size, bold=True, color=color)
    return p


def set_cell_shading(cell, fill):
    tc_pr = cell._tc.get_or_add_tcPr()
    shd = tc_pr.find(qn("w:shd"))
    if shd is None:
        shd = OxmlElement("w:shd")
        tc_pr.append(shd)
    shd.set(qn("w:fill"), fill)


def set_cell_border(cell, color="DADCE0", size="6"):
    tc_pr = cell._tc.get_or_add_tcPr()
    borders = tc_pr.find(qn("w:tcBorders"))
    if borders is None:
        borders = OxmlElement("w:tcBorders")
        tc_pr.append(borders)
    for edge in ("top", "left", "bottom", "right"):
        tag = f"w:{edge}"
        element = borders.find(qn(tag))
        if element is None:
            element = OxmlElement(tag)
            borders.append(element)
        element.set(qn("w:val"), "single")
        element.set(qn("w:sz"), size)
        element.set(qn("w:space"), "0")
        element.set(qn("w:color"), color)


def set_cell_text(cell, text, bold=False, size=10.5, color=INK):
    cell.vertical_alignment = WD_CELL_VERTICAL_ALIGNMENT.CENTER
    cell.text = ""
    p = cell.paragraphs[0]
    set_paragraph_style(p, after=0)
    p.alignment = WD_ALIGN_PARAGRAPH.LEFT
    run = p.add_run(text)
    set_run_font(run, size=size, bold=bold, color=color)


def set_table_widths(table, widths):
    for row in table.rows:
        for idx, width in enumerate(widths):
            row.cells[idx].width = Inches(width)


def add_callout(doc, title, body, fill=LIGHT_GRAY):
    table = doc.add_table(rows=1, cols=1)
    table.alignment = WD_TABLE_ALIGNMENT.CENTER
    cell = table.cell(0, 0)
    set_cell_shading(cell, fill)
    set_cell_border(cell, color="DADCE0", size="4")
    cell.width = Inches(6.5)
    p = cell.paragraphs[0]
    set_paragraph_style(p, before=2, after=2)
    run = p.add_run(title)
    set_run_font(run, size=11, bold=True, color=DARK_BLUE)
    p2 = cell.add_paragraph()
    set_paragraph_style(p2, after=2)
    run2 = p2.add_run(body)
    set_run_font(run2, size=10.5, color=INK)
    doc.add_paragraph()


def add_bullet(doc, text):
    p = doc.add_paragraph(style="List Bullet")
    set_paragraph_style(p, after=4)
    if p.runs:
        p.runs[0].text = text
        set_run_font(p.runs[0], size=11, color=INK)
    else:
        run = p.add_run(text)
        set_run_font(run, size=11, color=INK)
    return p


def add_number(doc, text):
    p = doc.add_paragraph(style="List Number")
    set_paragraph_style(p, after=4)
    if p.runs:
        p.runs[0].text = text
        set_run_font(p.runs[0], size=11, color=INK)
    else:
        run = p.add_run(text)
        set_run_font(run, size=11, color=INK)
    return p


def add_simple_table(doc, headers, rows, widths=None):
    table = doc.add_table(rows=1, cols=len(headers))
    table.alignment = WD_TABLE_ALIGNMENT.CENTER
    if widths:
        set_table_widths(table, widths)
    for idx, header in enumerate(headers):
        cell = table.rows[0].cells[idx]
        set_cell_shading(cell, LIGHT_BLUE)
        set_cell_border(cell)
        set_cell_text(cell, header, bold=True, size=10.3, color=DARK_BLUE)
    for row in rows:
        cells = table.add_row().cells
        for idx, value in enumerate(row):
            set_cell_border(cells[idx])
            set_cell_text(cells[idx], value, size=9.8)
    doc.add_paragraph()
    return table


def add_flow(doc):
    steps = [
        ("1", "読み込み", "sourcePreviewだけ作る"),
        ("2", "範囲とベース", "像領域と未露光ベースを指定"),
        ("3", "反転実行", "RollProfile + EditRecipeで処理"),
        ("4", "処理済み表示", "processedPreviewをキャッシュ"),
        ("5", "書き出し", "元RAWから再計算"),
    ]
    table = doc.add_table(rows=1, cols=len(steps))
    table.alignment = WD_TABLE_ALIGNMENT.CENTER
    for idx, (num, title, body) in enumerate(steps):
        cell = table.cell(0, idx)
        set_cell_shading(cell, "F6FAFE" if idx % 2 == 0 else "FFFFFF")
        set_cell_border(cell, color="B9C7D8", size="6")
        cell.width = Inches(1.3)
        cell.text = ""
        p = cell.paragraphs[0]
        p.alignment = WD_ALIGN_PARAGRAPH.CENTER
        set_paragraph_style(p, after=2)
        r = p.add_run(num)
        set_run_font(r, size=13, bold=True, color=BLUE)
        p2 = cell.add_paragraph()
        p2.alignment = WD_ALIGN_PARAGRAPH.CENTER
        set_paragraph_style(p2, after=2)
        r2 = p2.add_run(title)
        set_run_font(r2, size=10.2, bold=True, color=INK)
        p3 = cell.add_paragraph()
        p3.alignment = WD_ALIGN_PARAGRAPH.CENTER
        set_paragraph_style(p3, after=0)
        r3 = p3.add_run(body)
        set_run_font(r3, size=8.5, color=MUTED)
    doc.add_paragraph()


def build_doc():
    doc = Document()
    section = doc.sections[0]
    section.page_width = Inches(8.5)
    section.page_height = Inches(11)
    section.top_margin = Inches(1)
    section.bottom_margin = Inches(1)
    section.left_margin = Inches(1)
    section.right_margin = Inches(1)
    section.header_distance = Inches(0.492)
    section.footer_distance = Inches(0.492)

    styles = doc.styles
    normal = styles["Normal"]
    normal.font.name = "Calibri"
    normal._element.rPr.rFonts.set(qn("w:eastAsia"), "Yu Gothic")
    normal.font.size = Pt(11)

    title = doc.add_paragraph()
    set_paragraph_style(title, after=3)
    title.alignment = WD_ALIGN_PARAGRAPH.LEFT
    r = title.add_run("SilverTurn 反転処理ワークフロー入門")
    set_run_font(r, size=25, bold=True, color="0B2545")
    subtitle = add_para(
        doc,
        "RAW読み込みからプレビュー、フィルムベースWB、濃度ベース反転 v2、書き出しまでを初心者向けに整理した説明資料（2026-06-08時点）",
        size=11.5,
        color=MUTED,
        after=10,
    )
    subtitle.alignment = WD_ALIGN_PARAGRAPH.LEFT
    add_callout(
        doc,
        "この資料の前提",
        "SilverTurnは、読み込みと反転処理を分けています。写真を開いただけでは反転や補正は実行されず、反転ボタンを押した後に processedPreview が作られます。",
        fill=GREEN,
    )

    add_heading(doc, "1. まず全体像", 1)
    add_para(
        doc,
        "SilverTurnの反転処理は、単純に画像を読み込んで色を反転するだけではありません。RAWの状態、フィルムベース、像領域、プレビュー解像度、GPU/CPUの処理経路を分けて扱います。",
    )
    add_flow(doc)
    add_simple_table(
        doc,
        ["概念", "意味", "初心者向けの言い換え"],
        [
            ("sourceImage", "読み込んだだけの元画像。反転や編集を混ぜない。", "ネガの原本"),
            ("sourcePreview", "sourceImageから作る軽い表示用画像。", "まず画面にすぐ出す下見"),
            ("processedPreview", "反転ボタン後に作る処理済みプレビュー。", "ポジ化した下見"),
            ("Export replay", "書き出し時に元ソースを再openして処理を再実行する。", "本番出力は原本から作り直す"),
        ],
        widths=[1.35, 3.0, 2.15],
    )

    add_heading(doc, "2. 読み込み時にやること", 1)
    add_para(
        doc,
        "ファイルまたはフォルダを開くと、最初に行うのは「反転」ではなく「確認とプレビュー作成」です。ここで素早く表示するためにプロキシが使われます。",
    )
    for item in [
        "拡張子とメタデータを確認し、RAW / TIFF / JPEG / PNG / FFF などの形式を判定します。",
        "RAWでは可能ならBayerセンサー情報から軽いプロキシを作ります。D3D12が使える環境では、このプロキシ生成をGPUに渡せます。",
        "sourcePreviewでは、反転、フィルムベース除去、編集スライダー、LUT補正を混ぜません。",
        "フォルダ内の他画像はバックグラウンドで先読みしますが、現在画像の表示を優先します。",
    ]:
        add_bullet(doc, item)
    add_callout(
        doc,
        "重要",
        "読み込み直後に色が変わったように見える場合は、反転処理ではなく、RAWデコード、カメラWB、カメラ行列、表示変換、またはプロキシ生成の問題として切り分けます。",
        fill=GOLD,
    )

    add_heading(doc, "3. 反転前の準備: 像領域とフィルムベース", 1)
    add_para(
        doc,
        "カラーネガでは、写真部分だけでなくフィルムの未露光ベース色も重要です。SilverTurnでは、この情報を RollProfile に入れて反転モデルへ渡します。",
    )
    add_simple_table(
        doc,
        ["操作", "何を測っているか", "処理への影響"],
        [
            ("像領域指定", "写真として扱う範囲", "濃度レンジや統計をこの範囲から取る"),
            ("WB取得", "未露光フィルムベースのRGB", "ネガ特有のオレンジ/ベース色を正規化する"),
            ("ベース領域指定", "診断用の未露光領域", "自動推定の確認やログに使う"),
        ],
        widths=[1.35, 2.35, 2.8],
    )
    add_para(
        doc,
        "現在の設計では、密度反転パネルのWB取得は「編集WB」ではなく「フィルムベース測定」です。ここで得た値をTemp/Tintにも同時適用すると、同じベース色を二重に補正して青やシアンに寄る可能性があるため、編集WBは動かしません。",
    )

    add_heading(doc, "4. 反転ボタンを押した後", 1)
    add_para(
        doc,
        "反転ボタンを押すと、SilverTurnは現在の RollProfile と EditRecipe を固定したスナップショットとしてバックエンドに渡します。UIは画像処理を直接持たず、backend eventを受け取って表示を更新します。",
    )
    for step in [
        "まず現在選択中の画像を最優先で processedPreview にします。",
        "その後、読み込まれているセット全体を順番に処理し、処理済みミニプレビューをキャッシュします。",
        "既に処理済みキャッシュがある画像へ戻る場合は、再反転せずにキャッシュを表示します。",
        "設定が変わった場合だけ、影響を受ける processedPreview を無効化して再生成します。",
    ]:
        add_number(doc, step)
    add_simple_table(
        doc,
        ["状態", "ユーザーから見える動き", "内部で起きていること"],
        [
            ("ProcessingLoadedSet", "反転中の進捗表示", "現在画像から順にloaded setを処理"),
            ("ProcessedReady", "処理済み画像を切替可能", "processedPreview cacheを利用"),
            ("EditingCurrentImage", "選択中画像だけ編集反映", "EditRecipeを現在画像にだけ適用"),
            ("ApplyingCurrentEditToAll", "全てに適用の進捗表示", "同じ編集を全画像へ順次再処理"),
        ],
        widths=[1.75, 2.1, 2.65],
    )

    doc.add_section(WD_SECTION.NEW_PAGE)
    add_heading(doc, "5. 画像の中で行われる主な計算", 1)
    add_para(
        doc,
        "実際の画像処理は render DAG と呼べる段階的な流れで進みます。プレビューではプロキシ画像を使い、書き出しでは元ソースを再openして同じ意味の処理をフル解像度で再実行します。",
    )
    add_simple_table(
        doc,
        ["順番", "ステージ", "説明"],
        [
            ("1", "RAW/TIFF/raster decode", "元データを読み、ImageBufferへ変換する"),
            ("2", "sensor normalization", "black level / white levelを扱いやすい範囲に正規化する"),
            ("3", "capture WB", "カメラ/RAW由来のホワイトバランスを適用する"),
            ("4", "camera transform", "カメラ色空間から作業色空間へ変換する"),
            ("5", "roll normalization", "RollProfileのベース情報を使う"),
            ("6", "negative inversion", "ネガ濃度をポジ側の明るさ・色へ変換する"),
            ("7", "auto exposure / range", "像領域内の統計から見やすいレンジを作る"),
            ("8", "EditRecipe", "露出、Temp/Tint、コントラスト、クロップなどを適用する"),
            ("9", "display/output transform", "画面や書き出し形式に合うsRGB等へ変換する"),
            ("10", "cache / tile / encode", "プレビューはキャッシュ、書き出しはファイル保存する"),
        ],
        widths=[0.55, 1.85, 4.1],
    )

    add_heading(doc, "6. 反転コア: 濃度ベース反転 v2", 1)
    add_para(
        doc,
        "現在の主処理は、単純な 1.0 - RGB ではありません。フィルムを通ってきた光を「透過率」として見て、それを写真フィルムの考え方に近い「光学濃度」に変換してから、ポジ画像の階調へ写像します。",
    )
    add_callout(
        doc,
        "初心者向けの直感",
        "ネガ上で濃い部分は、元のシーンでは明るかった部分です。そこで SilverTurn は、まずネガの濃さ D を計算し、濃いほどポジで明るくなるように並べ替えます。",
        fill=GREEN,
    )
    add_simple_table(
        doc,
        ["段階", "式 / 処理", "意味"],
        [
            ("入力", "linear RGB", "RAW/TIFFなどから得た線形RGB。8bit画像として途中処理しない。"),
            ("黒レベル", "signal = input - black", "現状は多くの経路で black=[0,0,0]。将来RAW metadata接続を強化する。"),
            ("フィルムベース", "base_signal = base_rgb - black", "WB取得でクリックした未露光フィルムベースを基準にする。"),
            ("相対透過率", "T = signal / base_signal", "未露光ベースに近い部分は T が約1。濃いネガ部分は T が小さい。"),
            ("光学濃度", "D = -log10(T)", "Tが小さいほどDは大きい。ネガの濃さを数値化する段階。"),
            ("濃度レンジ", "Dの0.5% / 99.5%など", "像領域だけを使い、RGBチャンネル別に黒点/白点を決める。"),
            ("ポジ化", "P = (D - blackD) / (whiteD - blackD)", "ここでポジの明暗に並べ替える。最後に 1.0 - P はしない。"),
            ("仕上げ", "contrast / exposure / clamp", "0.5中心のコントラスト、露光微調整、最後の0..1 clamp。"),
            ("描画", "noise -> tone -> saturation -> gamut -> sRGB", "色ノイズを軽く抑え、表示/保存できる画像へ変換する。"),
        ],
        widths=[1.15, 2.15, 3.2],
    )
    add_para(
        doc,
        "チャンネル別の濃度レンジが既定になっているのは、赤チャンネルの濃度幅が他チャンネルより狭いネガで、共通の輝度レンジを使うとシアンや緑に寄りやすいためです。RGBごとに濃度の黒点・白点を取ることで、各チャンネルの有効な階調を使います。",
    )
    add_simple_table(
        doc,
        ["モード", "役割", "初心者向けの見方"],
        [
            ("Density", "本番に近い主処理", "通常はこれを見る"),
            ("Monochrome", "Dの明暗だけを見る", "色ではなく濃度の順序が正しいか確認"),
            ("RawNormalized", "反転前の入力を見る", "RAW/デコード確認"),
            ("Transmittance", "Tを表示", "フィルムベースが白寄りなら基準が合っている"),
            ("DensityPreview", "Dを表示", "未露光ベースが黒寄りなら濃度計算が自然"),
            ("ClipWarning", "白飛び/黒つぶれ/invalidを見る", "計算破綻の場所を探す"),
            ("Simple", "1.0 - RGBだけ", "反転モデルではなく表示診断用"),
        ],
        widths=[1.35, 2.35, 2.8],
    )

    add_heading(doc, "7. ノイズ低減と表示仕上げ", 1)
    add_para(
        doc,
        "濃度から P_linear を作った後、すぐにsRGBへ変換するのではなく、軽量なフィルムノイズ低減と表示仕上げを通します。これは反転そのものとは分けて考えます。",
    )
    add_simple_table(
        doc,
        ["段階", "何をするか", "注意点"],
        [
            ("P_linear", "濃度写像後の線形RGB", "ここが反転コアの主成果物"),
            ("film noise reduction", "輝度を守りながら主に色差ノイズを抑える", "既定は chroma_light"),
            ("tone curve", "輝度Yにだけトーンをかける", "色相を崩しにくくするためRGB比を保つ"),
            ("saturation", "輝度Yの周りで彩度調整", "既定standardは少し彩度を足す"),
            ("gamut mapping", "範囲外の色を収める", "既定は desaturate_to_fit"),
            ("sRGB output", "画面やJPEG/PNG向けに変換", "Linear Rec.2020からlinear sRGBを経由してsRGB化"),
        ],
        widths=[1.55, 2.7, 2.25],
    )

    add_heading(doc, "8. プレビューと書き出しは目的が違う", 1)
    add_simple_table(
        doc,
        ["項目", "プレビュー", "書き出し"],
        [
            ("目的", "操作にすぐ反応する", "最終画像を正確に保存する"),
            ("入力", "source proxy / processed proxy", "元RAW/TIFFを再open"),
            ("解像度", "Auto / 540p / 720p / 1080p / 1440p / Original", "Low / Medium / High / Original"),
            ("キャッシュ", "積極的に使う", "最終出力にはproxy cacheを使わない"),
            ("GPU", "RAW proxyや表示変換、反転の一部に使う", "反転・出力変換に使える場合だけ使う"),
            ("速度優先度", "高い", "正確性と指定解像度が優先"),
        ],
        widths=[1.2, 2.6, 2.7],
    )
    add_callout(
        doc,
        "なぜ書き出しでプロキシを使わないのか",
        "プロキシは画面表示を速くするための縮小データです。最終出力に使うと、元RAWの解像度やディテールを失うため、書き出しでは必ず元ソースから再計算します。",
        fill=GREEN,
    )

    add_heading(doc, "9. GPUはどこで使われるか", 1)
    add_para(
        doc,
        "Windowsでは本番処理の主軸はD3D12です。CUDAは検出・自己診断・一部の実験的なregion-density経路に関わりますが、すべての処理がCUDAになるわけではありません。",
    )
    add_simple_table(
        doc,
        ["処理", "主な担当", "補足"],
        [
            ("RAW decode / LibRaw", "CPU", "RAWを読む入口はCPUライブラリが中心"),
            ("Bayer RAW proxy", "D3D12またはCPU", "対応RAWならGPU proxyで高速化できる"),
            ("display/output sRGB", "D3D12またはCPU", "画面表示や出力変換の後段"),
            ("density inversion", "D3D12 / CUDA実験 / CPU", "設定と対応範囲によってfallbackする"),
            ("JPEG/PNG/TIFF encode", "CPU", "ファイル形式への保存はCPU中心"),
        ],
        widths=[1.75, 1.75, 3.0],
    )
    add_para(
        doc,
        "重要なのはGPU使用率の見た目だけではありません。SilverTurnでは selected adapter / actual adapter / LUID / GPU timestamp / fallback reason をログや診断で確認できるようにして、どのGPUで処理したかを証明する方針です。",
    )

    add_heading(doc, "10. 色がおかしい時の切り分け", 1)
    add_simple_table(
        doc,
        ["症状", "まず疑う場所", "確認ポイント"],
        [
            ("反転前から色が変", "RAW decode / RGB順 / camera transform", "CPU source previewとGPU identityを比較"),
            ("反転後だけ青い", "film-base WB / base ROI / 二重補正", "未露光ベースを正しくサンプルしているか"),
            ("余白だけピンク", "non-image margin policy / 像領域", "像領域外を統計に混ぜていないか"),
            ("画像切替で再処理", "processedPreview cache", "cache keyにproxy/recipe/roll profileが入っているか"),
            ("書き出しが小さい", "ExportResolution / export decode", "Low/Medium/High/Originalの指定を確認"),
        ],
        widths=[1.55, 2.1, 2.85],
    )

    add_heading(doc, "11. 現時点の制限", 1)
    for item in [
        "現行の region_color_negative_v0_1 は、RAW CFA平面ではなく、demosaic後の f32 RGB に対する濃度ベース近似です。",
        "RAW metadata由来のblack / white levelを反転設定へ完全自動接続する作業は、まだ強化余地があります。",
        "FFF / DNGなどの難しいRAW差分は、LibRawとフォールバック経路の対応範囲に依存します。",
        "プレビューと書き出しは同じ意味の処理を共有しますが、プレビューは空間的に縮小されたproxyなので完全な画素一致を保証するものではありません。",
        "ICCのバイナリ埋め込みは未実装で、現状は色メタデータをsidecar JSONとして記録する方針です。",
    ]:
        add_bullet(doc, item)

    add_heading(doc, "12. 用語集", 1)
    add_simple_table(
        doc,
        ["用語", "説明"],
        [
            ("RollProfile", "ロールやフィルムに共通する反転条件。像領域、フィルムベース、余白扱いなどを持つ。"),
            ("EditRecipe", "非破壊編集の設定。露出、Temp/Tint、コントラスト、クロップなど。"),
            ("Proxy", "高速表示のために縮小・簡略化した画像。最終書き出しには使わない。"),
            ("Render DAG", "どの処理段階を再利用し、どこから再計算するかを管理する処理グラフ。"),
            ("Fallback", "GPUなどの高速経路が使えない時にCPUなどの安全経路へ切り替えること。"),
            ("Export replay", "書き出し時に元ソースから同じ反転・編集を再実行すること。"),
        ],
        widths=[1.45, 5.05],
    )

    add_heading(doc, "13. 覚えておくべき3つのルール", 1)
    add_callout(
        doc,
        "Rule 1",
        "読み込み時はsourcePreviewだけ。反転や編集は混ぜない。",
        fill=LIGHT_BLUE,
    )
    add_callout(
        doc,
        "Rule 2",
        "反転ボタン後にprocessedPreviewを作る。キャッシュ済みなら再処理しない。",
        fill=LIGHT_BLUE,
    )
    add_callout(
        doc,
        "Rule 3",
        "書き出しは必ず元ソースから再計算する。プレビュー用プロキシを最終出力に使わない。",
        fill=LIGHT_BLUE,
    )

    add_heading(doc, "14. 参照した現行実装と資料", 1)
    for item in [
        "crates/silverturn-core/src/color/neutral_negative.rs: 濃度ベース反転、ノイズ低減、表示仕上げ、診断モード",
        "crates/silverturn-core/src/render/engine.rs: preview / export replay / cache / GPU fallback",
        "crates/silverturn-core/src/render/types.rs: SourceAsset, RawMeta, RollProfile, EditRecipe, CacheKey",
        "docs/current_color_inversion_algorithm.md: region_color_negative_v0_1 の仕様メモ",
        "docs/raw_render_pipeline.md: RAW import, proxy, render DAG, export replay の設計メモ",
    ]:
        add_bullet(doc, item)

    footer = doc.sections[0].footer.paragraphs[0]
    footer.alignment = WD_ALIGN_PARAGRAPH.RIGHT
    run = footer.add_run("SilverTurn inversion workflow guide")
    set_run_font(run, size=9, color=MUTED)

    OUT_DOCX.parent.mkdir(parents=True, exist_ok=True)
    doc.save(OUT_DOCX)
    print(OUT_DOCX)


if __name__ == "__main__":
    build_doc()
