import re,html,sys
S=sys.argv[1]; OUT=sys.argv[2]
src=open('/Users/acezanne/CascadeProjects/soundcraft/site/site.js').read()
import json
strokes=json.loads(re.search(r'const STROKES = (\[.*?\]);\n',src).group(1))
def path(s):
    at=lambda i:s[min(max(i,0),len(s)-1)]
    d=f"M{s[0][0]} {s[0][1]}"
    for i in range(len(s)-1):
        a,b,c,e=at(i-1),at(i),at(i+1),at(i+2)
        d+="C%.1f %.1f %.1f %.1f %d %d"%(b[0]+(c[0]-a[0])/6,b[1]+(c[1]-a[1])/6,c[0]-(e[0]-b[0])/6,c[1]-(e[1]-b[1])/6,c[0],c[1])
    return d
D=''.join(path(s) for s in strokes)
end=strokes[2][-1]; st=strokes[0][0]
mark=f'''<svg class="wordmark" viewBox="-14 -14 1250 414" role="img" aria-label="tangents">
<defs><linearGradient id="neon" gradientUnits="userSpaceOnUse" x1="0" y1="0" x2="1220" y2="0"><stop offset="0" stop-color="#7fe3ff"/><stop offset=".3" stop-color="#7f9bff"/><stop offset=".62" stop-color="#a77bff"/><stop offset="1" stop-color="#c9a2ff"/></linearGradient></defs>
<path class="halo" d="{D}"/><path class="core" d="{D}"/><circle cx="{st[0]}" cy="{st[1]}" r="8"/><circle cx="{end[0]}" cy="{end[1]}" r="8"/></svg>'''
parts=[]
cur=None
for line in open('outline.txt'):
    line=line.rstrip('\n')
    if not line.strip(): continue
    if line.startswith('# '):
        i,t,s=[x.strip() for x in line[2:].split('|')]; cur=dict(id=i,t=t,s=s,ch=[]); parts.append(cur)
    elif line.startswith('- '):
        i,t,s=[x.strip() for x in line[2:].split('|')]; cur['ch'].append([i,t,s,[]])
    elif line.startswith('  * '):
        i,t,s=[x.strip() for x in line[4:].split('|')]; cur['ch'][-1][3].append((i,t,s))
    elif line.startswith('@'): cur['ch'].append(line[1:])
import struct
def size(name):
    a=[struct.unpack('>II',open(f'{OUT.rsplit("/",1)[0]}/figures/{name}-{t}.png','rb').read(24)[16:]) for t in ('dark','light')]
    assert a[0]==a[1],name
    return a[0]
n=[0]
def fig(m):
    n[0]+=1; name,cap,alt=[x.strip() for x in m.group(1).split('|')]
    w,h=size(name)
    im=lambda th:f'<img class="on-{th}" src="figures/{name}-{th}.png" width="{w}" height="{h}" alt="{html.escape(alt)}">'
    small=f' style="max-width:{round(w*.6)}px"' if w<1000 else ''
    return f'<figure id="fig-{name}"{small}>\n{im("dark")}\n{im("light")}\n<figcaption>{html.escape(cap,quote=False)}</figcaption>\n</figure>'
# Chapters are HTML, or the short notation of the .txt files:
#   = id | Title        the chapter            == id | Title   a section       === Title   a sub-heading
#   1. text  - text     steps, a list          ^ caption, || head | head, | cell | cell   a table
#   ! Title. text       a note                 FIG name | caption | alt        a figure
#   [label] {cmd z} `path` <#id:Text> *lead*   a label, keys, a path, a link, a bold lead-in; ~C~ a name (casing)
def inline(t):
    t=html.escape(t,quote=False)
    keep=[]
    def hold(x): keep.append(x); return f'\x00{len(keep)-1}\x00'
    t=re.sub(r'`([^`]+)`',lambda m:hold(f'<code>{m.group(1)}</code>'),t)
    t=re.sub(r'\[([^\]]+)\]',lambda m:hold(f'<b class="ui">{m.group(1)}</b>'),t)
    t=re.sub(r'\{([^}]+)\}',lambda m:hold(' '.join(f'<kbd>{k}</kbd>' for k in m.group(1).split(' '))),t)
    t=re.sub(r'&lt;#([\w-]+):([^&]+)&gt;',r'<a href="#\1">\2</a>',t)
    t=re.sub(r'\*([^*]+)\*',r'<strong>\1</strong>',t)
    t=re.sub(r'~([^~]+)~',r'<span class="name">\1</span>',t)
    return re.sub('\x00(\\d+)\x00',lambda m:keep[int(m.group(1))],t)
def short(src):
    o=[]; sec=False; mode=None; head=None
    def close():
        nonlocal mode
        if mode: o.append({'ol':'</ol>','ul':'</ul>','table':'</tbody></table>'}[mode])
        mode=None
    cells=lambda l:[inline(c.strip()) for c in re.split(r' \| | \|$',l.strip()+' ')]
    for l in src.split('\n'):
        l=l.rstrip()
        if not l: close(); continue
        m=re.match(r'(=+) (.*)',l)
        if m:
            close(); n=len(m.group(1)); t=[x.strip() for x in m.group(2).split('|')]
            if n==1: o.append(f'<section class="chapter written" id="{t[0]}">\n<h3>{inline(t[1])}</h3>')
            elif n==2:
                if sec: o.append('</section>')
                sec=True; o.append(f'\n<section id="{t[0]}">\n<h4>{inline(t[1])}</h4>')
            else: o.append(f'<h5>{inline(t[0])}</h5>')
        elif l.startswith('FIG '): close(); o.append(l)
        elif l.startswith('^ '): close(); mode='table'; o.append(f'<table>\n<caption>{inline(l[2:])}</caption>'); head=False
        elif l.startswith('|| '):
            if mode!='table': close(); mode='table'; o.append('<table>')
            o.append('<thead><tr>'+''.join(f'<th>{c}</th>' for c in cells(l[3:]))+'</tr></thead>\n<tbody>'); head=len(cells(l[3:]))
        elif l.startswith('| '):
            c=cells(l[2:]); assert mode=='table' and len(c)==head,(head,l)
            o.append('<tr>'+''.join(f'<td>{x}</td>' for x in c)+'</tr>')
        elif re.match(r'\d+\. ',l) or l.startswith('- '):
            k='ul' if l[0]=='-' else 'ol'
            if mode!=k: close(); mode=k; o.append(f'<{k}>')
            o.append('<li>'+inline(l.split(' ',1)[1])+'</li>')
        elif l.startswith('! '):
            close(); t,b=l[2:].split('. ',1); o.append(f'<p class="note"><strong>{inline(t)}.</strong> {inline(b)}</p>')
        else: close(); o.append(f'<p>{inline(l)}</p>')
    close()
    if sec: o.append('</section>')
    return '\n'.join(o)+'\n</section>'
def chapter(f):
    src=open(f).read().rstrip()
    return re.sub(r'^FIG (.*)$',fig,short(src) if f.endswith('.txt') else src,flags=re.M)
o=[]
stub=lambda s:f'<p class="scope">Covers: {s}</p>'
for p in parts:
    o.append(f'\n<section class="part" id="{p["id"]}">\n<h2>{p["t"]}</h2>\n<p class="scope">Covers: {p["s"]}</p>')
    for c in p['ch']:
        if isinstance(c,str): o.append(chapter(c)); continue
        o.append(f'<section class="chapter stub" id="{c[0]}">\n<h3>{c[1]}</h3>\n{stub(c[2])}')
        for s in c[3]: o.append(f'<section class="stub" id="{s[0]}">\n<h4>{s[1]}</h4>\n{stub(s[2])}\n</section>')
        o.append('</section>')
    o.append('</section>')
page=f'''<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>tangents manual</title>
<meta name="color-scheme" content="dark light">
<link rel="preconnect" href="https://api.fontshare.com">
<link rel="preconnect" href="https://cdn.fontshare.com" crossorigin>
<link rel="stylesheet" href="https://api.fontshare.com/v2/css?f[]=satoshi@1,2&display=swap">
<link rel="stylesheet" href="manual.css">
<script src="manual.js"></script>
</head>
<body>
<!-- One page holds the whole manual, so one print gives the whole PDF. Numbers, the table of
     contents and the "not written yet" marks are made by manual.js from the headings and from
     class="stub". To write a chapter: replace its scope line, and take "stub" off its section.
     Casing: write sentences and headings with their capitals. manual.js lowers the first letter
     of each sentence, heading, item, cell, caption and link to a section for the flow setting.
     A proper name that can stand there goes in <span class="name">: Windows, a note name (C).
     Words with two capitals or a digit (MIDI, macOS, A4) need no mark. Text in code, kbd and
     class="ui" is never changed. -->
<header class="cover">
{mark}
<h1>Manual</h1>
<p class="note" id="notice"><strong>Preliminary.</strong> This is automatically generated documentation for a beta version of tangents. It is subject to change, may be incomplete, and may differ from the program.</p>
</header>
<nav class="toc" aria-label="Table of contents">
<div class="bar"><a class="top" href="#top">tangents manual</a><button class="open" type="button" aria-expanded="false" aria-controls="toc-list">contents</button><label class="case" title="casing: all lower, flow, regular"><span aria-hidden="true">a</span><input type="range" min="0" max="2" step="1" value="1" aria-label="casing"><span aria-hidden="true">Aa</span></label><button class="theme" type="button">light</button></div>
<div id="toc-list"><h2 class="toc-title">Contents</h2><noscript><p>The table of contents needs JavaScript.</p></noscript></div>
</nav>
<main>
{chr(10).join(o)}
</main>
</body>
</html>
'''
page=re.sub(r'<code>([^<]{1,16})</code>',r'<code class="nb">\1</code>',page)
# A long path may break after a separator.
page=re.sub(r'<code>([^<]+)</code>',lambda m:'<code>'+re.sub(r'(?<=\w)([/\\])',r'\1<wbr>',m.group(1))+'</code>',page)
# A short interface label stays on one line, and punctuation stays with the label, key or path before it.
page=re.sub(r'<b class="ui">([^<]{1,26})</b>',r'<b class="ui nb">\1</b>',page)
KEYS=r'<kbd>[^<]*</kbd>(?: <kbd>[^<]*</kbd>)*'
page=re.sub(r'(\(?)('+KEYS+r'|<b class="ui nb">[^<]*</b>|<code class="nb">[^<]*</code>)([.,;:)]*)',
    lambda m:'<span class="nb">'+m.group(0)+'</span>' if m.group(1) or m.group(3) or '</kbd> ' in m.group(2) else m.group(0),page)
page=re.sub(r'(\d) %','\\1&nbsp;%',page)
page=re.sub(r'(?<=[ >])(tg-\w+)(?=[ ,.])',r'<span class="nb">\1</span>',page)
# Proper names are marked for the casing setting (see manual.js), in running text only.
NAMES=re.compile(r'\b(Windows|Linux|Apple|Intel|JavaScript|Catmull-Rom|General(?= MIDI)|Audio Units)\b')
head,body=page.split('</header>',1); out=[]; skip=[]
for t in re.split(r'(<!--.*?-->|<[^>]+>)',body,flags=re.S):
    if t.startswith('<!--'): pass
    elif t.startswith('</'):
        if skip and skip[-1]==t[2:-1]: skip.pop()
    elif t.startswith('<'):
        tag=re.match(r'<(\w+)',t).group(1)
        if tag!='wbr' and skip and tag==skip[-1] or tag in('code','kbd','button') or 'class="ui' in t or 'class="name"' in t: skip.append(tag)
    elif not skip: t=NAMES.sub(r'<span class="name">\1</span>',t)
    out.append(t)
page=head+'</header>'+''.join(out)
open(OUT,'w').write(page)
