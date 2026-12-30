#!/usr/bin/env python3
"""The website: python3 site/build.py makes it in site/out. The docs are the Markdown files in site/docs, in the order here.
--serve [address:port] shows it as well. Needs nothing but Python."""
import html, json, os, re, shutil, sys
os.chdir(os.path.dirname(os.path.abspath(__file__)))
REPO = 'https://github.com/edvin/afk'
PAGES = [('Start', ['start', 'sessions', 'agents']), ('More with agents', ['helpers', 'accounts', 'worktrees']),
         ('Everywhere', ['browser', 'machines', 'reboots']), ('Make it yours', ['settings', 'scripts', 'programs']),
         ('Look it up', ['commands', 'trouble', 'windows', 'tmux', 'inside'])]
SIZES, bad = json.load(open('sizes.json')), []
SMALL = {'tree', 'new'}
slug = lambda t: re.sub(r'[^a-z0-9]+', '-', re.sub(r'<[^>]+>|[\'’"]', '', html.unescape(t)).lower()).strip('-')
plain = lambda t: html.unescape(re.sub(r'<[^>]+>', '', t))

def size(n): w, h = SIZES[n]; return f'width="{w}" height="{h}"'
def picture(n, alt, img, small=None):
    s = ''
    if small: s += ''.join(f'<source media="(max-width:760px){m}" srcset="{img}{t}-{small}.webp" {size(f"{t}-{small}")}>' for t, m in (('dark', ' and (prefers-color-scheme:dark)'), ('light', '')))
    return f'<picture>{s}<source media="(prefers-color-scheme:dark)" srcset="{img}dark-{n}.webp"><img src="{img}light-{n}.webp" {size("light-" + n)} alt="{html.escape(alt)}" loading="lazy"></picture>'

def inline(t, page):
    keep = []
    def put(x): keep.append(x); return f'\0{len(keep) - 1}\0'
    t = re.sub(r'`([^`]+)`', lambda m: put(f'<code{" class=one" if len(m[1]) < 24 else ""}>{html.escape(m[1], False)}</code>'), t)
    t = re.sub(r'</?kbd>', lambda m: put(m[0]), t)
    t = html.escape(t, False)
    def link(m):
        u = m[2]
        if not u.startswith('http'):
            f, _, h = u.partition('#')
            LINKS.append((page, f[:-3] if f else page, h))
            u = (f[:-3] + '.html' if f else '') + ('#' + h if h else '')
        return f'<a href="{u}">{m[1]}</a>'
    t = re.sub(r'\[([^\]]+)\]\(([^)]+)\)', link, t)
    t = re.sub(r'\*\*(.+?)\*\*', r'<b>\1</b>', t)
    while '\0' in t: t = re.sub(r'\0(\d+)\0', lambda m: keep[int(m[1])], t)
    return t

LINKS, HEADS = [], {}
def markdown(src, page):
    """The Markdown these docs use: headings, paragraphs, lists, tables, code, notes and pictures."""
    out, heads, L, i = [], [], src.split('\n'), 0
    special = lambda l: re.match(r'(#|```|> |- |\||!\[)', l)
    while i < len(L):
        l = L[i]
        if not l.strip(): i += 1; continue
        if l.startswith('```'):
            lang, b = l[3:], []
            i += 1
            while L[i] != '```': b.append(L[i]); i += 1
            i += 1
            show = lambda x: ('<span class="p">❯ </span>' if lang == 'sh' and x.strip() else '') + html.escape(x, False)
            out.append('<div class="code"><pre tabindex="0"><code>' + '\n'.join(map(show, b)) + '</code></pre></div>')
        elif l.startswith('#'):
            n, t = len(l) - len(l.lstrip('#')), inline(l.lstrip('# '), page)
            if n == 1: title = plain(t); out.append(f'<h1>{t}</h1>')
            else: heads.append((slug(t), plain(t))); out.append(f'<h{n} id="{slug(t)}"><a href="#{slug(t)}">{t}</a></h{n}>')
            i += 1
        elif l.startswith('> '):
            b = []
            while i < len(L) and L[i].startswith('>'): b.append(L[i][1:].strip()); i += 1
            out.append(f'<div class="note"><p>{inline(" ".join(b), page)}</p></div>')
        elif l.startswith('- '):
            b = []
            while i < len(L) and L[i].startswith('- '): b.append(L[i][2:]); i += 1
            out.append('<ul>' + ''.join(f'<li>{inline(x, page)}</li>' for x in b) + '</ul>')
        elif l.startswith('|'):
            r = []
            while i < len(L) and L[i].startswith('|'): r.append([c.strip().replace('\\|', '|') for c in re.split(r'(?<!\\)\|', L[i])[1:-1]]); i += 1
            th = ''.join(f'<th scope="col">{inline(c, page)}</th>' for c in r[0])
            head = f'<thead><tr>{th}</tr></thead>' if any(r[0]) else ''
            c = 'cmp' if len(r[0]) > 2 else 'cmds' if page == 'commands' else ''
            out.append(f'<div class="table"><table class="{c}">{head}<tbody>' + ''.join('<tr>' + ''.join(f'<td>{inline(c, page)}</td>' for c in x) + '</tr>' for x in r[2:]) + '</tbody></table></div>')
        elif m := re.match(r'!\[([^\]]*)\]\((\S+)\)', l):
            out.append(f'<figure{" class=small" if m[2] in SMALL else ""}><div class="shot still">{picture(m[2], m[1], "../img/", {"wt": "wt-s", "list": "list-s"}.get(m[2]))}</div></figure>'); i += 1
        else:
            b = []
            while i < len(L) and L[i].strip() and not (b and special(L[i])): b.append(L[i]); i += 1
            out.append(f'<p>{inline(" ".join(b), page)}</p>')
    HEADS[page] = [h for h, _ in heads]
    return title, heads, out

shutil.rmtree('out', ignore_errors=True)
os.makedirs('out/docs')
shutil.copytree('img', 'out/img')
for f in ('site.css', 'front.js', 'install.sh', 'install.ps1'): shutil.copy(f, 'out')
for f in ('docs.css', 'docs.js'): shutil.copy(f, 'out/docs')
open('out/.nojekyll', 'w').close()

# The docs.
front = open('index.src.html').read()
icon = re.search(r'<link rel="icon"[^\n]*', front)[0]
order = [p for _, l in PAGES for p in l]
made = {p: markdown(open(f'docs/{p}.md').read(), p) for p in order}
for f in os.listdir('docs'):
    if f[:-3] not in order: bad.append(f'docs/{f} is on no list')
search = []
for n, p in enumerate(order):
    title, heads, body = made[p]
    at, texts = (title, f'{p}.html'), {}
    for x in body:
        if m := re.match(r'<h2 id="([^"]+)">', x): at = (plain(x), f'{p}.html#{m[1]}')
        texts.setdefault(at, []).append(plain(x).replace('❯ ', ''))
    search += [{'h': h, 'p': title, 'u': u, 't': ' '.join(t)} for (h, u), t in texts.items()]
    here = ' aria-current="page"'
    nav = ''.join(f'<h2>{g}</h2>' + ''.join(f'<a href="{q}.html"{here if q == p else ""}>{html.escape(made[q][0], False)}</a>' for q in l) for g, l in PAGES)
    toc = '<h2>On this page</h2>' + ''.join(f'<a href="#{i}">{html.escape(t, False)}</a>' for i, t in heads) if len(heads) > 1 else ''
    step = (f'<a href="{order[n - 1]}.html"><small>Previous</small>{made[order[n - 1]][0]}</a>' if n else '') + (f'<a class="fwd" href="{order[n + 1]}.html"><small>Next</small>{made[order[n + 1]][0]}</a>' if n + 1 < len(order) else '')
    about = html.escape(plain(next(x for x in body if x.startswith('<p>'))))
    open(f'out/docs/{p}.html', 'w').write(f'''<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><meta name="color-scheme" content="light dark">
<meta name="description" content="{about}"><title>{html.escape(title)} · afk</title>
{icon}
<link rel="stylesheet" href="../site.css"><link rel="stylesheet" href="docs.css"></head>
<body class="docs">
<header class="bar"><a class="logo" href="../" aria-label="afk, front page">afk<i></i></a><button type="button" class="menu" aria-expanded="false">Pages</button>
<div class="find" role="search"><input type="search" placeholder="Search the docs" aria-label="Search the docs" autocomplete="off" spellcheck="false"><ul hidden></ul></div><a class="gh" href="{REPO}">GitHub</a></header>
<div class="page"><nav class="pages" aria-label="Docs">{nav}</nav>
<main>{chr(10).join(body)}
<div class="next">{step}</div></main>
<nav class="here" aria-label="On this page">{toc}</nav></div>
<script src="docs.js"></script></body></html>
''')
json.dump(search, open('out/docs/search.json', 'w'), ensure_ascii=False)
open('out/docs/index.html', 'w').write('<!doctype html><meta charset="utf-8"><title>afk docs</title><meta http-equiv="refresh" content="0;url=start.html"><a href="start.html">The docs</a>')

# The front page.
def shot(m):
    n, alt, opt = m[1], m[2], m[3].split()
    o = dict(x.split('=') for x in opt if '=' in x)
    c = 'shot' + ''.join(' ' + x for x in ('crop', 'phone') if x in opt)
    st = ''.join(f'--{k}:{o[k]};' for k in 'zl' if k in o)
    p = picture(n, alt, 'img/', o.get('small'))
    return f'<button type="button" class="{c}"{f" style={chr(34)}{st}{chr(34)}" if st else ""} title="Full size">{p.replace(chr(32) + "loading=" + chr(34) + "lazy" + chr(34), "") if "eager" in opt else p}</button>'
front = re.sub(r'\{\{shot (\S+) "([^"]*)"([^}]*)\}\}', shot, front)
front = re.sub(r'\{\{img (\S+) "([^"]*)"\}\}', lambda m: f'<img src="img/{m[1].replace("/", "-")}.webp" {size(m[1].replace("/", "-"))} alt="{m[2]}">', front)
front = front.replace('{{nav}}', ''.join(f'<a href="#s{i}"><b>{i}</b><span>{t}</span></a>' for i, t in enumerate('afk tabs themes agents helpers accounts worktrees browser start&nbsp;to&nbsp;end scripts'.split())))
for u in re.findall(r'href="docs/([a-z]*)(?:\.html)?(?:#([a-z0-9-]+))?"', front): LINKS.append(('front page', u[0] or 'start', u[1]))
if '{{' in front: bad.append('something unfilled on the front page')
open('out/index.html', 'w').write(front)

for page, to, h in LINKS:
    if to not in HEADS: bad.append(f'{page} links to {to}, which isn\'t there')
    elif h and h not in HEADS[to]: bad.append(f'{page} links to {to}#{h}, which isn\'t there')
if bad: sys.exit('\n'.join(bad))
print(f'{len(order)} pages of docs in site/out')
if '--serve' in sys.argv:
    from http.server import ThreadingHTTPServer, SimpleHTTPRequestHandler
    from functools import partial
    a = (sys.argv[sys.argv.index('--serve') + 1:] or ['127.0.0.1:7500'])[0]
    print(f'http://{a}/')
    ThreadingHTTPServer((a.split(':')[0], int(a.split(':')[1])), partial(SimpleHTTPRequestHandler, directory='out')).serve_forever()
