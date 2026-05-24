#!/usr/bin/env python3
"""md2reveal.py — 将 Marp Markdown 转为 reveal.js HTML 幻灯片

用法: python3 md2reveal.py TEST-REPORT.slides.md > slides.html
      python3 md2reveal.py TEST-REPORT.slides.md -o slides.html
"""

import sys
import re
import json
import os
from html import escape

def parse_frontmatter(lines):
    """提取 YAML frontmatter（首对 --- 之间的内容），返回 (meta_dict, remaining_lines)"""
    if not lines or lines[0].strip() != '---':
        return {}, lines
    end = 1
    while end < len(lines) and lines[end].strip() != '---':
        end += 1
    meta = {}
    for line in lines[1:end]:
        line = line.strip()
        if ':' in line:
            k, _, v = line.partition(':')
            meta[k.strip()] = v.strip().strip('"').strip("'")
    return meta, lines[end+1:]

def strip_marp_comments(line):
    """去掉 Marp 注释 <!-- ... -->，同时提取背景色"""
    bg = None
    m = re.search(r'backgroundColor:\s*(#[0-9a-fA-F]{6,8})', line)
    if m:
        bg = m.group(1)
    line = re.sub(r'<!--.*?-->', '', line).strip()
    return line, bg

def md_to_reveal(md_text):
    lines = md_text.split('\n')
    meta, lines = parse_frontmatter(lines)

    # 按 --- 切幻灯片
    slides_raw = []
    current = []
    for line in lines:
        if line.strip() == '---':
            if current:
                slides_raw.append(current)
                current = []
        else:
            current.append(line)
    if current:
        slides_raw.append(current)

    slides_html = []
    bg_default = meta.get('backgroundColor', '#1a1a2e')

    for idx, slide_lines in enumerate(slides_raw):
        # 过滤 Marp 注释、提取背景色
        clean = []
        bg = bg_default
        is_lead = False
        is_invert = False
        for line in slide_lines:
            stripped, found_bg = strip_marp_comments(line)
            if found_bg:
                bg = found_bg
            if 'class: lead' in line or '_class: lead' in line:
                is_lead = True
            if 'class: invert' in line or '_class: invert' in line:
                is_invert = True
            if stripped:
                clean.append(stripped)

        if not clean:
            continue

        slide_text = '\n'.join(clean)

        # 检测是否含代码块（已有 <pre> 标记），否则处理 Markdown
        # 对代码块做 HTML 转义保护
        def escape_code_blocks(text):
            """保护 ``` 代码块内部不被误转义"""
            parts = text.split('```')
            out_parts = []
            for i, part in enumerate(parts):
                if i % 2 == 0:  # 非代码块
                    out_parts.append(part)
                else:  # 代码块
                    lang = ''
                    content = part
                    first_nl = part.find('\n')
                    if first_nl > 0 and not part[0].isspace():
                        lang = part[:first_nl]
                        content = part[first_nl+1:]
                    escaped = escape(content)
                    out_parts.append(f'<pre><code class="language-{escape(lang)}">{escaped}</code></pre>')
            return ''.join(out_parts)

        slide_text = escape_code_blocks(slide_text)

        # 简单的 Markdown → HTML 行内转换
        def inline_md(text):
            """将行内 markdown 转为 HTML"""
            # **bold**
            text = re.sub(r'\*\*(.+?)\*\*', r'<strong>\1</strong>', text)
            # *italic*
            text = re.sub(r'(?<!\*)\*(?!\*)(.+?)(?<!\*)\*(?!\*)', r'<em>\1</em>', text)
            # `code`
            text = re.sub(r'`([^`]+)`', r'<code>\1</code>', text)
            return text

        def process_lines(text):
            """处理段落级元素"""
            lines = text.split('\n')
            out = []
            in_table = False
            table_rows = []
            in_list = False
            list_type = None

            for line in lines:
                stripped = line.strip()

                # 跳过空行
                if not stripped:
                    if in_table and table_rows:
                        out.append(build_table(table_rows))
                        table_rows = []
                        in_table = False
                    if in_list:
                        out.append(f'</{list_type}>')
                        in_list = False
                        list_type = None
                    continue

                # 水平行内分割线 (--- 或 *** 独立行)
                if re.match(r'^[-*]{3,}\s*$', stripped):
                    if in_table and table_rows:
                        out.append(build_table(table_rows))
                        table_rows = []
                        in_table = False
                    out.append('<hr>')
                    continue

                # 标题
                hm = re.match(r'^(#{1,6})\s+(.+)$', stripped)
                if hm:
                    level = len(hm.group(1))
                    text = inline_md(hm.group(2))
                    if in_table and table_rows:
                        out.append(build_table(table_rows))
                        table_rows = []
                        in_table = False
                    if in_list:
                        out.append(f'</{list_type}>')
                        in_list = False
                    out.append(f'<h{level}>{text}</h{level}>')
                    continue

                # 表格行
                if '|' in stripped and stripped.startswith('|'):
                    # 分隔行
                    if re.match(r'^[\|:\-\s]+\|', stripped):
                        continue
                    in_table = True
                    cells = [c.strip() for c in stripped.split('|') if c.strip()]
                    table_rows.append(cells)
                    continue

                if in_table and table_rows:
                    out.append(build_table(table_rows))
                    table_rows = []
                    in_table = False

                # 无序列表
                lm = re.match(r'^[-*+]\s+(.+)$', stripped)
                if lm:
                    if not in_list:
                        in_list = True
                        list_type = 'ul'
                        out.append('<ul>')
                    out.append(f'<li>{inline_md(lm.group(1))}</li>')
                    continue
                if in_list:
                    out.append(f'</{list_type}>')
                    in_list = False
                    list_type = None

                # Blockquote
                qm = re.match(r'^>\s+(.+)$', stripped)
                if qm:
                    out.append(f'<blockquote>{inline_md(qm.group(1))}</blockquote>')
                    continue

                # 纯文本段落
                out.append(f'<p>{inline_md(stripped)}</p>')

            if in_table and table_rows:
                out.append(build_table(table_rows))
            if in_list:
                out.append(f'</{list_type}>')

            return '\n'.join(out)

        def build_table(rows):
            if not rows:
                return ''
            html = '<table>\n'
            # Header row
            html += '<thead><tr>'
            for cell in rows[0]:
                html += f'<th>{inline_md(cell)}</th>'
            html += '</tr></thead>\n'
            if len(rows) > 1:
                html += '<tbody>\n'
                for row in rows[1:]:
                    html += '<tr>'
                    for cell in row:
                        html += f'<td>{inline_md(cell)}</td>'
                    html += '</tr>\n'
                html += '</tbody>\n'
            html += '</table>'
            return html

        body_html = process_lines(slide_text)

        # 构建 section
        props = []
        if bg:
            bg_escaped = escape(bg)
            props.append(f'data-background-color="{bg_escaped}"')
        if is_lead or is_invert:
            props.append('class="lead"')

        props_str = ' ' + ' '.join(props) if props else ''
        slides_html.append(f'<section{props_str}>\n{body_html}\n</section>')

    return slides_html, meta

def build_html(slides, meta, title=None):
    theme = meta.get('theme', 'default')
    if not title:
        title = meta.get('title', 'Agent3 v2 测试报告')

    slides_content = '\n\n'.join(slides)

    # 从 Marp style 提取颜色方案，映射到 reveal.js CSS
    bg_main = meta.get('backgroundColor', '#1a1a2e')

    return f'''<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="UTF-8">
<meta name="viewport" content="width=device-width, initial-scale=1.0">
<title>{escape(title)}</title>
<link rel="stylesheet" href="https://cdn.jsdelivr.net/npm/reveal.js@5.1.0/dist/reset.css">
<link rel="stylesheet" href="https://cdn.jsdelivr.net/npm/reveal.js@5.1.0/dist/reveal.css">
<link rel="stylesheet" href="https://cdn.jsdelivr.net/npm/reveal.js@5.1.0/dist/theme/dracula.css" id="theme">
<style>
  .reveal {{ font-family: 'Noto Sans SC', 'Segoe UI', system-ui, sans-serif; }}
  .reveal h1 {{ color: #e94560; font-size: 2.2em; }}
  .reveal h2 {{ color: #f5a623; font-size: 1.5em; }}
  .reveal h3 {{ color: #4ecca3; }}
  .reveal .lead {{ text-align: center; }}
  .reveal .lead h1 {{ font-size: 2.8em; }}
  .reveal code {{ background: #2a2a4a; color: #4ecca3; padding: 2px 8px; border-radius: 4px; }}
  .reveal pre code {{ background: #1a1a2e; padding: 15px; border-radius: 8px; font-size: 0.7em; line-height: 1.4; max-height: 500px; }}
  .reveal table {{ font-size: 0.65em; margin: auto; }}
  .reveal th {{ background: #2a2a4a; color: #f5a623; padding: 8px 12px; }}
  .reveal td {{ background: #1a1a3e; padding: 6px 12px; }}
  .reveal blockquote {{ background: #16213e; border-left: 4px solid #f5a623; padding: 10px 20px; }}
  .reveal strong {{ color: #4ecca3; }}
  .reveal em {{ color: #f5a623; }}
  .reveal hr {{ border-color: #333; }}
  .columns {{ display: flex; gap: 20px; justify-content: center; }}
  .columns > div {{ flex: 1; }}
  .reveal ul {{ display: block; }}
  .reveal .small {{ font-size: 0.7em; color: #888; }}
  .reveal .progress {{ color: #e94560; }}
</style>
</head>
<body>
<div class="reveal">
<div class="slides">

{slides_content}

</div>
</div>
<script src="https://cdn.jsdelivr.net/npm/reveal.js@5.1.0/dist/reveal.js"></script>
<script>
  Reveal.initialize({{
    controls: true,
    progress: true,
    center: true,
    hash: true,
    slideNumber: true,
    transition: 'slide',
    backgroundTransition: 'fade',
    plugins: []
  }});
</script>
</body>
</html>'''

def main():
    args = sys.argv[1:]
    infile = None
    outfile = None

    for i, a in enumerate(args):
        if a == '-o' and i + 1 < len(args):
            outfile = args[i + 1]
        elif a.startswith('-'):
            continue
        elif infile is None:
            infile = a

    if not infile:
        print('用法: python3 md2reveal.py TEST-REPORT.slides.md [-o slides.html]', file=sys.stderr)
        sys.exit(1)

    with open(infile, 'r', encoding='utf-8') as f:
        md_text = f.read()

    slides, meta = md_to_reveal(md_text)
    html = build_html(slides, meta, title=infile.replace('.md', ''))

    if outfile:
        with open(outfile, 'w', encoding='utf-8') as f:
            f.write(html)
        print(f'✅ {outfile} ({len(slides)} 页)', file=sys.stderr)
    else:
        print(html)

if __name__ == '__main__':
    main()
