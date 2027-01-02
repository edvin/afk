"""afk on Windows, for real: python test_windows.py [afk.exe]. Uses a home and session folder of its own."""
import base64, json, os, re, shutil, socket, struct, subprocess, sys, tempfile, threading, time, urllib.request, urllib.error
BIN = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else r'target\release\afk.exe')
T = os.path.realpath(tempfile.mkdtemp(prefix='afk')); HOME = os.path.join(T, 'home'); FAKE = os.path.join(T, 'bin')
for d in (HOME, FAKE, os.path.join(HOME, '.config', 'afk'), os.path.join(HOME, '.claude', 'projects')): os.makedirs(d)
for k in list(os.environ):
    if k.startswith(('AFK_', 'CLAUDE', 'CODEX')) or k == 'SSH_CONNECTION': del os.environ[k]
REAL = os.environ['USERPROFILE']
os.environ.update(USERPROFILE=HOME, AFK_DIR=os.path.join(T, 'run'), PATH=FAKE + ';' + os.environ['PATH'])
good, bad = 0, []

def afk(*a, ok=True, inp=None, t=60):
    r = subprocess.run([BIN, *a], capture_output=True, input=inp, timeout=t, text=True, encoding='utf-8', errors='replace')
    if ok and r.returncode: print('   afk', *a, '->', r.returncode, r.stdout, r.stderr)
    return r.stdout + r.stderr
def check(what, ok, more=''):
    global good
    if ok: good += 1; print('ok  ', what, flush=True)
    else: bad.append(what); print('FAIL', what, more, flush=True)
def until(f, s=15):
    end = time.time() + s
    while time.time() < end:
        try:
            if f(): return True
        except Exception: pass
        time.sleep(.1)
    return False
def ls(): return json.loads(afk('ls', '--json'))
def st(n): return next((s for s in ls() if s['name'] == n), None)
def screen(n): return afk('screen', n, '--history', '300')
def alive(pid): return f'"{pid}"' in subprocess.run(['tasklist', '/fi', f'PID eq {pid}', '/fo', 'csv', '/nh'], capture_output=True, text=True).stdout
def seen(n, what, name, s=15):
    ok = until(lambda: what in screen(n), s); check(name, ok, '' if ok else '\n---\n' + screen(n) + '\n---')

def starting():
    t = time.time(); afk('run', 'one', '-d', '-C', T, '--', 'cmd'); print('     started in %.0f ms' % ((time.time() - t) * 1000))
    check('a session starts, and the command that starts it ends', st('one') and st('one')['state'] == 'running', ls())
    afk('send', 'one', 'echo hel^lo-42 %AFK_SESSION%', '--enter')
    seen('one', 'hello-42 ' + (st('one') or {}).get('id', '?'), 'cmd takes typing and shows its screen')
    check('its folder is known', (st('one')['cwds'] or [''])[0].lower() == T.lower(), st('one')['cwds'])
    check('what runs in it is known', st('one')['runs'] == 'cmd', st('one')['runs'])
    check('its memory is known', (st('one')['memory'] or 0) > 100000, st('one')['memory'])
    afk('send', 'one', 'echo æøå 👻 €', '--enter'); seen('one', '\næøå 👻 €', 'letters of every kind')
    check('a name in use is refused', 'already' in afk('run', 'ONE', '-d', '--', 'cmd', ok=False))
    check('what cannot be found says so', 'not found' in afk('run', 'nope', '-d', '--', 'no-such-program', ok=False) + screen('nope')); afk('rm', 'nope')

def powershell():
    afk('new', 'shell', 'ps', '-d', '-C', T)
    check('the usual shell is PowerShell', until(lambda: st('ps')['runs'] in ('pwsh', 'powershell'), 30), st('ps'))
    until(lambda: 'PS ' in screen('ps'), 60)
    afk('send', 'ps', '"su"+"m-$(6*7)"', '--enter'); seen('ps', 'sum-42', 'PowerShell takes typing', 30)
    json.dump({'shell': 'cmd'}, open(os.path.join(HOME, '.config', 'afk', 'config.json'), 'w'))
    afk('new', 'shell', 'own', '-d'); check('the settings can name another shell', until(lambda: st('own')['runs'] == 'cmd'), st('own')); afk('rm', 'own')
    os.remove(os.path.join(HOME, '.config', 'afk', 'config.json'))

def inside():
    afk('new', 'shell', 'par', '-d', '-C', T); time.sleep(2); afk('send', 'par', f'& "{BIN}" new shell kid -d', '--enter')
    check('a session starts from inside another', until(lambda: st('kid') and st('kid')['state'] == 'running'), screen('par')); p = st('kid')['pid']
    afk('send', 'par', 'exit', '--enter'); check('and goes on when that one is done', until(lambda: st('par') is None) and st('kid')['pid'] == p and alive(p), ls()); afk('rm', 'kid')

def ending():
    afk('send', 'one', 'ping -n 60 127.0.0.1', '--enter')
    check('a program in front is named', until(lambda: st('one')['runs'] == 'ping'), st('one')['runs'])
    afk('send', 'one', '--key', 'ctrl-c'); check('Ctrl+C stops it', until(lambda: st('one')['runs'] == 'cmd'), st('one')['runs'])
    afk('send', 'one', 'start /b ping -n 300 127.0.0.1 >nul', '--enter'); until(lambda: st('one')['processes'] > 1)
    pl = lambda: json.loads(afk('ps', 'one', '--json'))[0]['processes']; until(lambda: len(pl()) > 1); l = pl(); print(afk('ps'))
    check('what runs in it is listed, the program it started with first', l[0]['main'] and l[0]['pid'] == st('one')['pid'] and len(l) == 2 and l[1]['short'].lower().startswith('ping') and '-n 300' in l[1]['command'] and l[1]['parent'] == l[0]['pid'] and l[1]['depth'] == 1, l)
    check('with its memory, time and folder', l[1]['memory'] > 100000 and abs(l[1]['started'] / 1000 - time.time()) < 60 and l[1]['cwd'].lower().rstrip('\\') == T.lower().rstrip('\\'), l)
    out = afk('kill', str(l[1]['pid'])); check('one is killed by its number', out.startswith('Killed ping') and not alive(l[1]['pid']) and alive(l[0]['pid']), out)
    check('the program it started with is not, nor one outside', 'own program' in afk('kill', str(l[0]['pid']), ok=False) and 'in a session here' in afk('kill', str(os.getpid()), '--force', ok=False) and alive(l[0]['pid']))
    srv = os.path.join(T, 'srv.py'); open(srv, 'w').write('import socket,time\ns=socket.socket(); s.bind(("127.0.0.1",38471)); s.listen()\nt=socket.socket(socket.AF_INET6); t.bind(("::1",38472)); t.listen()\nwhile True: pass\n')
    afk('run', 'srv', '-d', '--', sys.executable, srv); pv = lambda: [p for p in json.loads(afk('ps', 'srv', '--json'))[0]['processes'] if p['ports']]
    check('the ports one listens on, and what it does to the processor', until(lambda: pv() and pv()[0]['ports'] == [38471, 38472]) and pv()[0]['cpu'] > 20, afk('ps', 'srv') + screen('srv')); afk('rm', 'srv')
    afk('send', 'one', 'start /b ping -n 300 127.0.0.1 >nul', '--enter'); until(lambda: st('one')['processes'] > 1)
    p = subprocess.run(['powershell', '-NoProfile', '-c', "(Get-CimInstance Win32_Process -Filter \"name='ping.exe'\").ProcessId"], capture_output=True, text=True).stdout.split()
    pid = st('one')['pid']; t = time.time(); afk('rm', 'one'); print('     removed in %.0f ms' % ((time.time() - t) * 1000))
    check('removing ends everything in it', p and not alive(pid) and not any(alive(x) for x in p), p); check('and it is gone from the list', st('one') is None)
    afk('run', 'bad', '-d', '--', 'cmd', '/c', 'exit 130'); check('it says how it ended', until(lambda: st('bad')['state'] == 'ended') and 'interrupted' in st('bad')['why'], st('bad'))
    afk('shell', 'bad'); check('a shell in its place', until(lambda: st('bad')['state'] == 'shell'), st('bad')); afk('rm', 'bad')
    afk('run', 'job', '-d', '--rm', '--', 'cmd', '/c', 'exit 0'); check('--rm: gone when it ends well', until(lambda: st('job') is None), st('job'))
    out = afk('run', 'big', '-d', '--memory', '300M', '--', sys.executable, '-c', "x=[]\ntry:\n  while 1: x.append(bytearray(10<<20))\nexcept MemoryError: print('no more at', len(x)*10); input()")
    seen('big', 'no more at', 'a memory limit holds', 40); check('the limit is known', (st('big') or {}).get('memory_limit') == 300 << 20, out); afk('rm', 'big')

def keeping():
    afk('run', 'long', '-d', '--', 'cmd'); s = st('long')
    k = subprocess.run(['powershell', '-NoProfile', '-c', "(Get-CimInstance Win32_Process -Filter \"name='" + os.path.basename(BIN) + "'\" | ? CommandLine -match '" + s['id'] + "').ProcessId"], capture_output=True, text=True).stdout.split()
    check('one keeper each', len(k) == 1, k)
    subprocess.run(['taskkill', '/f', '/pid', *k[:1]], capture_output=True)
    check('without its keeper nothing is left running', until(lambda: not alive(s['pid']))); check('and it is said to be lost', st('long')['state'] == 'lost', st('long')); afk('rm', 'long'); check('and can be removed', st('long') is None)
    afk('run', 'was', '-d', '--', 'cmd'); i = st('was')['id']; afk('rename', 'was', 'is'); check('it can be renamed', st('is') and st('is')['id'] == i)
    check('upgrade: the same version already', 'this version already' in afk('upgrade', 'is')); afk('rm', 'is')
    afk('run', 'much', '-d', '--', 'cmd', '/c', 'for /l %i in (1,1,3000) do @echo line %i'); seen('much', 'line 3000', 'the last of a lot of output', 30); afk('rm', 'much')

def agents():
    js = os.path.join(FAKE, 'node_modules', 'claude-code', 'cli.js'); os.makedirs(os.path.dirname(js))
    open(js, 'w').write('''const fs=require('fs'),p=require('path'),a=process.argv.slice(2);const d=process.env.CLAUDE_CONFIG_DIR||p.join(process.env.USERPROFILE,'.claude');
if(a[0]==='auth'){console.log('{"loggedIn":true,"email":"x@example.com"}');process.exit()}
const i=a.findIndex(x=>x==='--session-id'||x==='--resume');fs.mkdirSync(p.join(d,'projects','p'),{recursive:true});fs.mkdirSync(p.join(d,'sessions'),{recursive:true});fs.writeFileSync(p.join(d,'projects','p',a[i+1]+'.jsonl'),'{}');fs.writeFileSync(p.join(d,'sessions',process.pid+'.json'),JSON.stringify({sessionId:a[i+1],status:'idle',statusUpdatedAt:Date.now()}));
console.log('GOT '+JSON.stringify(a)+' IN '+d);process.stdin.resume()''')
    open(os.path.join(FAKE, 'claude.cmd'), 'w').write('@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\nIF EXIST "%dp0%\\node.exe" (\r\n  SET "_prog=%dp0%\\node.exe"\r\n) ELSE (\r\n  SET "_prog=node"\r\n)\r\nendLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & "%_prog%"  "%dp0%\\node_modules\\claude-code\\cli.js" %*\r\n')
    say = 'one & two %PATH% "three" | four > x ^ !'
    afk('new', 'claude', 'cl', '-d', '-C', T, '--prompt', say)
    ok = until(lambda: 'GOT' in screen('cl'), 60); s = screen('cl').replace('\n', '')
    check('an agent installed by npm starts, and gets its prompt as it is', ok and json.dumps(say) in s, s)
    check('it is known for what it is, and where it is with its work', until(lambda: st('cl')['runs'] == 'claude' and st('cl')['turn'] == 'idle'), st('cl'))
    sid = st('cl')['session']; open(os.path.join(HOME, '.claude', 'settings.json'), 'w').write('{}')
    os.makedirs(os.path.join(HOME, '.claude-accounts', 'work'))
    r = afk('restart', 'cl', '-a', 'work'); ok = until(lambda: 'work' in screen('cl').replace('\n', '').split('GOT')[-1] and '--resume' in screen('cl').replace('\n', '').split('GOT')[-1])
    check('it moves to another account in the same conversation', ok and st('cl')['session'] == sid and st('cl')['account'] == 'work', r + screen('cl'))
    w = os.path.join(HOME, '.claude-accounts', 'work')
    check('which shares the usual folder', os.path.isfile(os.path.join(w, 'settings.json')) and os.path.isfile(os.path.join(w, 'projects', 'p', sid + '.jsonl')), os.listdir(w))
    print('     links:', {n: ('junction' if os.path.isjunction(os.path.join(w, n)) else 'link' if os.path.islink(os.path.join(w, n)) else 'own') for n in os.listdir(w)})
    afk('rm', 'cl'); print(afk('account', 'rm', 'claude', 'work')); check('removing the account leaves what it shared', not os.path.exists(w) and os.path.isfile(os.path.join(HOME, '.claude', 'projects', 'p', sid + '.jsonl')))

def rebooting():
    d = os.path.join(T, 'deep'); os.makedirs(d); run = os.environ['AFK_DIR']; kept = os.path.join(run, 'kept')
    json.dump({'shell': 'cmd'}, open(os.path.join(HOME, '.config', 'afk', 'config.json'), 'w'))
    afk('new', 'shell', 'b-sh', '-d', '-C', T); afk('send', 'b-sh', 'cd deep', '--enter'); afk('send', 'b-sh', 'echo was-he^re', '--enter')
    afk('new', 'claude', 'b-ag', '-d', '-C', T, '--prompt', 'do it once'); afk('run', 'b-srv', '-d', '--boot', '--', 'cmd', '/k', 'echo up'); afk('run', 'b-cmd', '-d', '--', 'cmd', '/k', 'echo half^-done'); afk('run', 'b-gone', '-d', '--', 'cmd'); afk('rm', 'b-gone')
    until(lambda: 'GOT' in screen('b-ag')); sid = st('b-ag')['session']; time.sleep(34); was = {s['name']: s['id'] for s in ls() if s['name'].startswith('b-')}
    subprocess.run(['taskkill', '/f', '/im', os.path.basename(BIN)], capture_output=True); time.sleep(1); check('the power is cut: all is lost', all(s['state'] == 'lost' for s in ls()), ls())
    open(os.path.join(kept, 'booted'), 'w').write('1'); print(afk('restore', '--boot')); now = {s['name']: s for s in ls() if s['name'].startswith('b-')}
    check('after a restart the sessions are back, as who they were', {n: s['id'] for n, s in now.items()} == was, now)
    check('an agent is in its conversation, and is not told again what to do', until(lambda: '--resume' in screen('b-ag') and sid in screen('b-ag').replace('\n', '')) and 'do it once' not in screen('b-ag'), screen('b-ag'))
    afk('send', 'b-sh', 'cd', '--enter'); check('a shell is in its folder, under what it showed', until(lambda: d.lower() in screen('b-sh').split('before the restart')[-1].lower()) and 'was-here' in screen('b-sh').split('before the restart')[0], screen('b-sh'))
    check('a command marked for it runs again, another is shown as it was', now['b-srv']['state'] == 'running' and now['b-cmd']['state'] == 'ended' and 'half-done' in screen('b-cmd'), now)
    check('once only', afk('restore', '--boot').strip() == '')
    for n in was: afk('rm', n)
    check('it can be set to come back at the start', 'log in' in afk('boot', 'on') and 'by themselves' in afk('boot') and 'any more' in afk('boot', 'off') and 'first run' in afk('boot'))
    os.remove(os.path.join(HOME, '.config', 'afk', 'config.json'))

def trees():
    r = os.path.join(T, 'repo'); g = lambda *a: subprocess.run(['git', '-C', r, '-c', 'user.name=x', '-c', 'user.email=x@example.com', *a], capture_output=True, text=True)
    os.makedirs(r); g('init', '-q'); g('commit', '-q', '--allow-empty', '-m', 'x')
    out = afk('run', 'tree', '-d', '-C', r, '--worktree', '--', 'cmd'); p = os.path.join(T, 'repo-wt', 'tree')
    check('a session in a git worktree', os.path.isdir(p) and (st('tree') or {}).get('cwd', '').lower() == p.lower(), out)
    check('it is on record', any(t['path'].lower() == p.lower() and t['session'] == 'tree' for t in json.loads(afk('wt', '--json', '--size'))), afk('wt'))
    check('and kept while in use', 'in use' in afk('wt', 'rm', 'tree', ok=False)); print(afk('rm', '--worktrees', 'tree')); check('and removed with its session', not os.path.exists(p))

def looking():
    # Seen from inside another session, told that it isn't one.
    afk('run', 'in', '-d', '-C', T, '--', 'cmd'); afk('run', 'view', '-d', '-C', T, '--', 'cmd', '/k', 'set AFK_SESSION=')
    check('it is not opened inside itself', 'in afk already' in afk('send', 'in', f'"{BIN}" a in', '--enter') + (time.sleep(2) or screen('in')), screen('in'))
    afk('send', 'view', 'echo be^fore', '--enter'); until(lambda: '\nbefore' in screen('view')); afk('send', 'view', f'"{BIN}" a in', '--enter')
    check('a session opens in a terminal, with tabs under it', until(lambda: 'in' in screen('view').strip().split('\n')[-1] and 'view' in screen('view').strip().split('\n')[-1]), screen('view'))
    afk('send', 'view', 'echo ty^ped', '--enter'); seen('in', '\ntyped', 'what is typed there gets to it'); seen('view', '\ntyped', 'and shows there')
    afk('send', 'view', '--key', 'ctrl-b', '--key', 's'); time.sleep(1); check('the list of sessions comes up', 'type to find' in screen('view'), screen('view')); afk('send', 'view', '--key', 'esc'); time.sleep(.5)
    afk('send', 'view', '--key', 'up', '--enter'); check('arrow keys work', until(lambda: screen('in').count('\ntyped') > 1), screen('in'))
    w = st('view')['cols']; full = ('abcdefghij' * 60)[:w]; afk('send', 'in', f'echo {full}', '--enter')
    check('a row as wide as the window shows its last letter', until(lambda: full in screen('in').split('\n')) and until(lambda: full in screen('view').split('\n'), 5), screen('view'))
    afk('send', 'view', '--key', 'ctrl-b', '--key', 'd'); seen('view', 'carries on', 'and it is left running'); s = screen('view'); check('under what the shell had on its screen', 0 < s.find('\nbefore') < s.find('carries on') and 'a in' in s, s); check('still there', st('in')['state'] == 'running'); afk('rm', 'view')

def ws(port, key, name):
    s = socket.create_connection(('127.0.0.1', port)); s.settimeout(10)
    s.sendall(f'GET /ws/{name}?cols=90&rows=30 HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: {base64.b64encode(os.urandom(16)).decode()}\r\nSec-WebSocket-Protocol: afk, {key}\r\n\r\n'.encode())
    b = b''
    while b'\r\n\r\n' not in b: b += s.recv(1)
    return s, b.decode()
def wsend(s, op, b): m = os.urandom(4); s.sendall(bytes([0x80 | op, 0x80 | len(b)]) + m + bytes(c ^ m[i % 4] for i, c in enumerate(b)))
def browser():
    with socket.socket() as x: x.bind(('127.0.0.1', 0)); port = x.getsockname()[1]
    p = subprocess.Popen([BIN, 'serve', '--addr', f'127.0.0.1:{port}'], stdout=subprocess.DEVNULL)
    try:
        key = open(os.path.join(HOME, '.config', 'afk', 'key')).read() if until(lambda: urllib.request.urlopen(f'http://127.0.0.1:{port}/').status) or os.path.exists(os.path.join(HOME, '.config', 'afk', 'key')) else ''
        get = lambda path: urllib.request.urlopen(urllib.request.Request(f'http://127.0.0.1:{port}{path}', headers={'Authorization': 'Bearer ' + key})).read()
        check('the web page lists the sessions', any(x['name'] == 'in' for x in json.loads(get('/api/ls'))['sessions']))
        s, h = ws(port, key, 'in'); check('a terminal opens in the browser', ' 101 ' in h, h)
        wsend(s, 2, b'echo we^b-ok\r'); got = b''
        try:
            while b'\nweb-ok' not in got and len(got) < 1 << 20: got += s.recv(65536)
        except socket.timeout: pass
        check('and takes typing', b'web-ok' in got, got[-400:])
        size = lambda: (st('in')['cols'], st('in')['rows']); o, _ = ws(port, key, 'in'); wsend(o, 1, b'110 35'); until(lambda: size() == (110, 35))
        wsend(s, 2, b'\x1b[<35;5;5M'); wsend(s, 2, b'\x1b[O'); time.sleep(1); check('moving the mouse over it leaves its size alone', size() == (110, 35), size())
        wsend(s, 2, b' '); check('typing takes it', until(lambda: size() == (90, 30)), size()); s.close(); o.close()
    finally: p.kill()
    p.wait()
    # Served without a window, from now on and at each login.
    run = lambda v: subprocess.run(['reg', 'query', r'HKCU\Software\Microsoft\Windows\CurrentVersion\Run', '/v', v], capture_output=True, text=True).stdout.strip()
    up = lambda: urllib.request.urlopen(f'http://127.0.0.1:{port}/', timeout=2).status == 200
    pid = lambda: open(os.path.join(os.environ['AFK_DIR'], 'web.pid')).read()
    out = afk('boot', 'on', '--serve', f'127.0.0.1:{port}'); check('the page is served without a window', 'without a window' in out and up() and alive(pid()), out)
    check('and at each login', 'serve --apart --addr' in run('afk-web') and 'restore --boot' in run('afk'), run('afk-web'))
    was = pid(); afk('serve', '--apart', '--addr', f'127.0.0.1:{port}'); check('started again, it takes the place of the one before', pid() != was and not alive(was) and until(up), (was, pid()))
    was = pid(); out = afk('boot', 'off'); check('and it can be turned off', not alive(was) and not run('afk-web') and not run('afk'), (alive(was), run('afk-web'), run('afk'), out))
    with socket.socket() as x:
        x.bind(('127.0.0.1', port)); x.listen(); out = afk('boot', 'on', '--serve', f'127.0.0.1:{port}'); check('an address in use is said', 'in use' in out, out)
    check('and it is served once that is free', until(lambda: up(), 20), open(os.path.join(os.environ['AFK_DIR'], 'web.log')).read()); afk('boot', 'off')

for part in (starting, powershell, inside, ending, keeping, agents, rebooting, trees, looking, browser):
    print('--', part.__name__)
    try: part()
    except Exception as e: import traceback; traceback.print_exc(); check(part.__name__ + ' went through', False, repr(e))
for s in ls(): afk('rm', s['id'])
check('nothing is left', not ls() and not [f for f in os.listdir(os.path.join(os.environ['AFK_DIR'], 'kept')) if f.endswith(('.json', '.screen'))] and not os.listdir(os.environ['AFK_DIR']) or set(f.split('.')[-1] for f in os.listdir(os.environ['AFK_DIR'])) <= {'lock', 'last', 'log', 'served', 'served-by', 'since', 'tickets', 'kept'}, os.listdir(os.environ['AFK_DIR']))
os.environ['USERPROFILE'] = REAL; shutil.rmtree(T, ignore_errors=True)
print(f'\n{good} checks passed' + (f', {len(bad)} FAILED:\n  ' + '\n  '.join(bad) if bad else ''))
sys.exit(bool(bad))
