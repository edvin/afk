#!/usr/bin/env python3
"""Runs afk for real, in a folder of its own: python3 test.py [path to afk]"""
import re,json,os,pty,shutil,subprocess,sys,tempfile,time,select,signal,fcntl,termios,struct
BIN=os.path.abspath(sys.argv[1] if len(sys.argv)>1 else 'target/release/afk'); LINUX=sys.platform=='linux'
D=tempfile.mkdtemp(prefix='ict',dir='/tmp'); os.environ['ZDOTDIR']='/tmp/afk-test-zsh'; os.makedirs('/tmp/afk-test-zsh',exist_ok=True); open('/tmp/afk-test-zsh/.zshrc','w').write('PS1="%~ %# "\n'); os.environ['AFK_DIR']=D
for k in('AFK_SESSION','AFK_ID','SSH_CONNECTION'): os.environ.pop(k,None)
n=0
def afk(*a,ok=True):
    r=subprocess.run([BIN,*a],capture_output=True,text=True,stdin=subprocess.DEVNULL,timeout=60)
    if ok and r.returncode: raise SystemExit(f'afk {a}: {r.stderr}')
    return r.stdout.strip() if ok else r.stderr.strip()
def st(x): return next((s for s in json.loads(afk('ls','--json')) if s['name']==x),None)
def ident(x): return st(x)['id']
def until(f,t=8):
    e=time.time()+t
    while time.time()<e:
        v=f()
        if v: return v
        time.sleep(.05)
def check(what,v):
    global n; n+=1; print(('ok   ' if v else 'FAIL ')+what,flush=True)
    if not v:
        # What everyone shows, for when this isn't tried at one's own desk.
        for x in json.loads(subprocess.run([BIN,'ls','--json'],capture_output=True,text=True).stdout or '[]'): print(f"--- {x['name']}: {x['state']} {x['why']}\n"+subprocess.run([BIN,'screen',x['name']],capture_output=True,text=True).stdout.rstrip())
        raise SystemExit(1)
def alive(m): return int(subprocess.run(['pgrep','-fc' if LINUX else '-f',m],capture_output=True,text=True).stdout.split('\n')[0] or 0) if LINUX else len(subprocess.run(['pgrep','-f',m],capture_output=True,text=True).stdout.split())
try:
    t=time.time(); afk('new','shell','one','-C','/tmp'); check(f'a shell starts ({(time.time()-t)*1000:.0f} ms)',st('one')['state']=='running')
    check('its name is taken','already' in afk('new','shell','one',ok=False)); check('odd names are refused',"can't be a name" in afk('new','shell','../x',ok=False))
    time.sleep(.5); afk('send','one','echo he""llo-$((40+2)) $AFK_SESSION; pwd','--enter'); check('it takes typing and shows its screen',until(lambda:'hello-42 '+ident('one') in afk('screen','one')))
    afk('send','one','env -u AFK_SESSION -u AFK_ID '+BIN+' a one','--enter'); check('it is not opened inside itself, also without its mark',until(lambda:'in afk already' in afk('screen','one')))
    # helpers
    afk('send','one',f'{BIN} new shell kid -d','--enter'); check('a session started inside another is its helper',until(lambda:(st('kid') or {}).get('parent')==st('one')['id'])); print(afk('ls'))
    # attach in a terminal of our own
    pid,fd=pty.fork()
    if pid==0: os.execv(BIN,[BIN,'a','one'])
    fcntl.ioctl(fd,termios.TIOCSWINSZ,struct.pack('HHHH',30,90,0,0)); os.kill(pid,signal.SIGWINCH)
    def rd(t=.6):
        b=b''; e=time.time()+t
        while time.time()<e:
            if select.select([fd],[],[],.05)[0]:
                try: b+=os.read(fd,65536)
                except OSError: break
        return b
    check('opening it shows what was there',b'hello-42' in rd(1)); check('it takes the size of the terminal',(st('one')['cols'],st('one')['rows'])==(90,29))
    os.write(fd,b'echo typed-$((1+1))\r'); check('typing works there',b'typed-2' in rd(1)); 
    def key(*k):
        for x in k: os.write(fd,x)
        return rd(.8)
    look=lambda: next((s['name'] for s in json.loads(afk('ls','--json')) if s['id']==open(D+'/last').read()),None)
    fcntl.ioctl(fd,termios.TIOCSWINSZ,struct.pack('HHHH',30,91,0,0)); os.kill(pid,signal.SIGWINCH); check('its bar has a tab for each session',b'kid' in rd(1))
    key(b'\x02',b'n'); check('Ctrl+B n goes to the next',look()=='kid'); key(b'\x02',b'\x02'); check('Ctrl+B twice goes back',look()=='one')
    key(b'\x1b[98;5u',b'1'); check('a number goes to that one, with newer keyboards too',look()=='kid'); key(b'\x02',b's'); key(b'on',b'\r'); check('s finds one by typing',look()=='one')
    key(b'\x02',b'c'); new=look(); check('c starts a shell',new not in('one','kid') and st(new)['state']=='running' and new=='tmp'); check('and asks nicely before removing',b'Everything running in it' in key(b'\x02',b'x')); key(b'n'); check('x asks first',st(new)); key(b'\x02',b'x'); key(b'\x1b[C',b'\r'); check('arrows and Enter keep it',st(new)); key(b'\x02',b'?'); key(b'\x1b[B',b'\x1b[B',b'\x1b[B',b'\r'); b=key(b'on'); check('and run a key from the list of them',b'Sessions' in b or look()==new); key(b'\x1b'); key(b'\x02',b'r'); key(b'\x15',b'fresh name',b'\r'); check('r renames it',look()=='fresh-name'); new='fresh-name'; key(b'\x02',b'x'); key(b'y'); check('then removes it and shows the one before',until(lambda:st(new) is None and look()=='one'))
    afk('send','one',"clear; seq 100; printf '\\033[?1049h\\033[2J\\033[Hfull'; read x; printf '\\033[?1049l'; echo back",'--enter'); check('a full-screen program shows',b'full' in rd(1)); key(b'\r'); time.sleep(3); b=key(b'\x1b[<64;5;5M'*5); check('the wheel scrolls back',b'\xef\x81\xa2' in b); 
    b=key(b'\x1b[<0;1;3M',b'\x1b[<32;3;3M',b'\x1b[<0;3;3m'); check('dragging copies',b'\x1b]52;c;' in b)
    os.write(fd,b'\x1b[200~echo pas\x02ted\x1b[201~'); time.sleep(.3); check("afk's key inside pasted text is text",look()=='one'); key(b'\x15',b'\x03')
    os.write(fd,b'\x02d'); check('Ctrl+B d leaves it',b'carries on' in rd(1)); os.waitpid(pid,0); check('and it goes on',st('one')['state']=='running')
    ident0=st('one')['id']; afk('rename','one','First'); check('renamed, it is the same session',st('First')['id']==ident0 and st('one') is None and st('kid')['parent']==ident0)
    check('a name in use is refused','already' in afk('rename','First','KID',ok=False)); afk('send','First','clear; afk() { '+BIN+' "$@"; }; afk rename one','--enter'); check('from inside it can be renamed too, by a program that knew the old name',until(lambda:st('one'))); 
    afk('new','shell','byebye','-d'); time.sleep(.5); afk('send','byebye','exit','--enter'); check('a shell you exit is gone',until(lambda:st('byebye') is None))
    afk('run','lines','--','sh','-c','seq 12; printf "\\033[5;1H"; exit 4'); t=until(lambda:st('lines')['state']=='ended' and afk('screen','lines')).split('\n'); check('the end is said under what was there',t[:12]==[str(i) for i in range(1,13)] and 'code 4' in ' '.join(t[12:])); afk('rm','lines')
    os.mkdir(D+'/One'); check('names differ by more than capitals',afk('new','shell','-d','-C',D+'/One')=='One-2'); afk('rm','One-2')
    p1,f1=pty.fork()
    if p1==0: os.execv(BIN,[BIN,'a'])
    out=b''; e=time.time()+4
    while time.time()<e and b'type to find' not in out:
        if select.select([f1],[],[],.05)[0]: out+=os.read(f1,65536)
    def more(t):
        e=time.time()+t
        while time.time()<e:
            if select.select([f1],[],[],.05)[0]:
                try: os.read(f1,65536)
                except OSError: break
    check('afk a has the list up',b'type to find' in out); more(.3); os.write(f1,b'\x1b'); more(.3); os.write(f1,b'\x02d'); more(1)
    os.waitpid(p1,0); check('a name alone says how',"afk a one" in afk('one',ok=False))
    afk('new','shell','ls','-d'); check('a command\'s word can be a name',st('ls')['state']=='running'); afk('rm','ls')
    # detached jobs
    afk('send','one','for i in $(seq 40); do (trap "" HUP TERM; nohup sleep 98765 >/dev/null 2>&1 &) ; done','--enter'); check('40 detached jobs run',until(lambda:alive('^sleep 98765')>=40))
    t=time.time(); afk('rm','one'); ms=(time.time()-t)*1000; check(f'rm ends it, its jobs and its helper ({ms:.0f} ms)',alive('^sleep 98765')==0 and st('one') is None and st('kid') is None)
    # endings
    afk('run','two','--','sh','-c','echo last words; exit 3'); s=until(lambda:st('two')['state']=='ended' and st('two')); check('an ended one stays, with why','code 3' in s['why'] and 'last words' in afk('screen','two'))
    afk('shell','two'); check('a shell in its place',st('two')['state']=='shell'); time.sleep(.6); afk('send','two','exit','--enter'); check('and back',until(lambda:st('two')['state']=='ended')); afk('resume','two'); check('started again',until(lambda:afk('screen','two','--history','99').count('last words')==2)); afk('rm','two')
    afk('run','gone','--rm','--','true'); check('--rm goes when it ends well',until(lambda:st('gone') is None))
    # keeper killed
    afk('new','shell','lost'); k=subprocess.run(['pgrep','-f','keep [0-9a-f]* lost'],capture_output=True,text=True).stdout.split(); [os.kill(int(p),9) for p in k]; check('a lost keeper is seen',until(lambda:st('lost')['state']=='lost')); afk('rm','lost'); check('and cleared',st('lost') is None)
    # crash and resume, with a stand-in for Claude Code
    b=os.path.join(D,'bin'); os.mkdir(b); open(b+'/claude','w').write('#!/bin/sh\necho "args: $@"; echo $$ > '+D+'/pid; exec sleep 5000\n'); os.chmod(b+'/claude',0o755); os.environ['PATH']=b+':'+os.environ['PATH']
    afk('new','claude','ag','--yolo'); check('an agent gets a conversation id',until(lambda:'--session-id' in afk('screen','ag'))); p=int(until(lambda:os.path.exists(D+'/pid') and open(D+'/pid').read().strip())); os.kill(p,signal.SIGKILL); check('one that crashes comes back by itself',until(lambda:st('ag')['state']=='running' and st('ag')['restarts']==1)); afk('rm','ag')
    # worktrees
    os.environ['HOME'],home=D+'/home',os.environ['HOME']; os.mkdir(D+'/home'); os.environ.update(GIT_AUTHOR_NAME='t',GIT_AUTHOR_EMAIL='t@t',GIT_COMMITTER_NAME='t',GIT_COMMITTER_EMAIL='t@t')
    r=D+'/repo'; g=lambda *a,at=r: subprocess.run(['git','-C',at,*a],check=True,capture_output=True,text=True).stdout.strip()
    os.mkdir(r); g('init','-q','-b','main'); open(r+'/a','w').write('a'); g('add','a'); g('commit','-qm','one')
    wt=lambda: {os.path.basename(t['path']):t for t in json.loads(subprocess.run([BIN,'wt','--json'],capture_output=True,text=True,cwd=r).stdout)}
    afk('new','shell','tree','-C',r,'--worktree'); w=os.path.realpath(D+'/repo-wt/tree'); check('a session in a worktree of its own',st('tree')['cwd']==w and g('branch','--show-current',at=w)=='tree')
    check("it's on record as its own and safe",wt()['tree']['session']=='tree' and wt()['tree']['safe']); check('not removed while in use','in use by tree' in afk('wt','rm',w,ok=False))
    afk('send','tree','git worktree add -q -b mine ../mine && cd ../mine && sleep 600','--enter'); check('one it made itself is noticed',until(lambda:(wt().get('mine') or {}).get('session')=='tree',25))
    open(w+'/new','w').write('x'); check('new files are seen',wt()['tree']['changed']==1 and not wt()['tree']['safe']); g('add','new',at=w); g('commit','-qm','two',at=w); check('and commits that are nowhere else',wt()['tree']['unpushed']==1)
    out=afk('rm','tree','--worktrees'); check('rm takes the empty one and keeps the one with work',not os.path.exists(D+'/mine') and os.path.exists(w) and 'nowhere else' in out)
    check('still refused by itself','nowhere else' in afk('wt','rm',w,ok=False)); g('merge','-q','tree'); check('merged, it can go',afk('wt','rm',w).startswith('removed') and not os.path.exists(w) and 'tree' not in g('branch')); os.environ['HOME']=home
    afk('new','claude','Ag2'); until(lambda:'args' in afk('screen','Ag2')); f=st('Ag2')['pid']; afk('restart','Ag2','--force'); check('restarted in place',st('Ag2')['state']=='running' and st('Ag2')['pid']!=f and st('Ag2')['restarts']==0); afk('send','Ag2','--typed','ab c'); check('typed text goes in as it is',until(lambda:'ab c' in afk('screen','Ag2')))
    j=json.loads(afk('screen','Ag2','--json','--ansi')); check('the screen as data',j['cols']>0 and len(j['cursor'])==2 and len(j['text'].split('\n'))==j['rows']); afk('rm','Ag2')
    # accounts, with a stand-in that has logins and conversations
    H=os.environ['HOME']=D+'/home2'; os.makedirs(H+'/.claude/skills'); open(H+'/.claude/.credentials.json','w').write('{}'); open(H+'/.claude/policy-limits.json','w').write('{}'); open(H+'/.claude.json','w').write('{"oauthAccount":{"x":1},"theme":"dark","someCache":2,"primaryApiKey":"k","customApiKeyResponses":{}}')
    open(b+'/claude','w').write("""#!/bin/sh
C=$(readlink -f "${CLAUDE_CONFIG_DIR:-$HOME/.claude}")
if [ "$1" = --settings ]; then case "$2" in *apiKeyHelper*api-key*) K=key-from-file;; esac; shift 2; [ "$1 $2" = "auth status" ] && { echo '{"loggedIn":true}'; exit; }; fi
case "$1 $2" in
"auth status") if [ -f "$C/.credentials.json" ]; then echo '{"loggedIn":true,"email":"'$(basename "$C")'@x","subscriptionType":"max"}'; else echo '{"loggedIn":false}'; exit 1; fi; exit;;
"auth login") case "$C" in *ask*|*account-*) echo "If the browser didn't open, visit:"; echo "https://claude.ai/oauth/authorize?x=$(printf %0400d 7)"; printf 'Paste code here if prompted > '; read c; sleep .3; [ "$c" = "good-code#1" ] || { echo "Login failed: bad code"; exit 1; };; esac; echo '{}' > "$C/.credentials.json"; exit;;
"auth logout") rm "$C/.credentials.json"; exit;;
esac
while [ $# -gt 0 ]; do case $1 in --session-id|--resume) how=$1; id=$2;; esac; shift; done
mkdir -p "$C/projects/p" "$C/sessions"; echo '{}' >> "$C/projects/p/$id.jsonl"; echo '{"status":"idle","sessionId":"'$id'"}' > "$C/sessions/$$.json"
echo "on $(basename "$C") $how $id $K"; was=$C; while :; do n=$(readlink -f "${CLAUDE_CONFIG_DIR:-$HOME/.claude}"); [ "$n" = "$was" ] || echo "now on $(basename "$n")"; was=$n; sleep .2; done
""")
    import threading
    seen={}
    def drain(fd):
        while True:
            try: x=os.read(fd,65536)
            except OSError: return
            if not x: return
            seen[fd]+=x
    def term(*a):
        pid,fd=pty.fork()
        if pid==0: os.execv(BIN,[BIN,*a])
        seen[fd]=b''; threading.Thread(target=drain,args=(fd,),daemon=True).start()
        fcntl.ioctl(fd,termios.TIOCSWINSZ,struct.pack('HHHH',30,110,0,0)); return pid,fd
    def upto(fd,w,t=8): until(lambda:w in seen[fd],t); return seen[fd]
    A=H+'/.claude-accounts'
    p1,f1=term('account','add','work'); out=upto(f1,b'work is signed in'); os.waitpid(p1,0); check('an account is added and signed in',b'work is signed in as work@x (max)' in out)
    own=json.load(open(A+'/work/.claude.json')); check('it shares all but what goes with the login',os.path.islink(A+'/work/projects') and os.path.islink(A+'/work/skills') and not os.path.lexists(A+'/work/policy-limits.json') and own=={'theme':'dark'})
    check('and is listed',[(x['name'],x['email'],x['signed_in']) for x in json.loads(afk('account','ls','claude','--json'))]==[('default','.claude@x',True),('work','work@x',True)])
    afk('new','claude','mover'); until(lambda:'on .claude --session-id' in afk('screen','mover')); conv=st('mover')['session']
    afk('restart','mover','-a','work'); check('an agent moves to it in the same conversation',until(lambda:f'on work --resume {conv}' in afk('screen','mover')) and st('mover')['account']=='work')
    check('an account in use is not removed','used by mover' in afk('account','rm','work',ok=False) and 'no claude account' in afk('account','rm','WORK',ok=False) and os.path.isdir(A+'/work'))
    os.makedirs(A+'/alone/projects'); open(A+'/alone/.credentials.json','w').write('{}'); os.makedirs(A+'/out'); f=st('mover')['pid']
    check('not to one where its conversation would be lost','would start over' in afk('restart','mover','-a','alone',ok=False)); check('nor to one not signed in','signed in' in afk('restart','mover','-a','out',ok=False)); check('nor to one that is not there',"no claude account" in afk('restart','mover','-a','nope',ok=False)); check('and it was never stopped',st('mover')['pid']==f and st('mover')['account']=='work')
    p1,fd=term('a','mover'); upto(fd,b'mover@work'); os.write(fd,b'\x02a'); out=upto(fd,b'not signed in'); check('Ctrl+B a shows them',b'Accounts' in out and b'not signed in' in out)
    for _ in range(3): os.write(fd,b'\x1b[A'); time.sleep(.1)
    os.write(fd,b'\r'); check('Enter opens one, with what can be moved to it',b'move here from work' in upto(fd,b'move here from work')); os.write(fd,b'\r'); check('and moves it to the one picked',until(lambda:st('mover')['account'] is None and ('now on .claude' if LINUX else f'on .claude --resume {conv}') in afk('screen','mover'))); time.sleep(.5)
    p=st('mover')['pid']; out=afk('move','mover','work'); check('moving it says how',('next request' if LINUX else 'carries on') in out and st('mover')['account']=='work' and (st('mover')['pid']==p)==LINUX)
    if LINUX: check('without being stopped, it is there',until(lambda:'now on work' in afk('screen','mover')) and os.path.realpath(H+'/.local/state/afk/on/'+ident('mover'))==os.path.realpath(A+'/work'))
    os.environ['ANTHROPIC_API_KEY']='sk-not-real'; afk('new','claude','mk'); del os.environ['ANTHROPIC_API_KEY']; until(lambda:'on .claude' in afk('screen','mk')); time.sleep(.5); afk('move','mk','work','--force'); check('one that was started with a key is restarted, to be without it','on work' in (until(lambda:(lambda t:'on work' in t and 'now on' not in t and t)(afk('screen','mk'))) or '')); afk('rm','mk')
    N2=tempfile.mkdtemp(dir='/tmp'); os.makedirs(N2+'/.claude-accounts/one'); subprocess.run([BIN,'account'],env={**os.environ,'HOME':N2,'AFK_DIR':N2+'/r'},capture_output=True); check('with a new usual folder an account shares what is made later too',all(os.path.islink(f'{N2}/.claude-accounts/one/{x}') for x in('projects','sessions','settings.json','history.jsonl'))); shutil.rmtree(N2)
    # One that has to be restarted: on Linux as if it was started by an older version.
    old=lambda:LINUX and os.remove(H+'/.local/state/afk/on/'+ident('mover'))
    def turn(x):
        s=st('mover'); a=H+'/.claude/sessions/'+str(s['pid'])+'.json'; json.dump({'status':x,'sessionId':s['session']},open(a,'w'))
    old(); turn('busy'); p=st('mover')['pid']; out=afk('move','mover','default'); time.sleep(4); check('one that works is moved later',"when it's done: it's working" in out and st('mover')['pid']==p and st('mover')['to']=='default' and 'then to default' in afk('ls'))
    turn('idle'); check('and is, once it is done',until(lambda:st('mover')['account'] is None and st('mover')['pid'] not in(p,None) and f'on .claude --resume {conv}' in afk('screen','mover'),15) and st('mover')['to'] is None)
    old(); turn('busy'); afk('move','mover','work'); check('it can be told to stay','stays on default' in afk('move','mover','default') and st('mover')['to'] is None); turn('idle')
    # quit while it was to be moved; a shell opened in its place; a restart under someone who waits
    afk('new','claude','m0'); until(lambda:'on .claude' in afk('screen','m0')); time.sleep(.5); LINUX and os.remove(H+'/.local/state/afk/on/'+ident('m0'))
    def turn0(x,said=None,cut=False):
        s=st('m0'); json.dump({'status':x,'sessionId':s['session'],'statusUpdatedAt':int(time.time()*1000)},open(H+f"/.claude/sessions/{s['pid']}.json",'w'))
        if said or cut: open(H+f"/.claude/projects/p/{s['session']}.jsonl",'a').write(json.dumps({'type':'user','message':{'content':[{'type':'text','text':'[Request interrupted by user]'}]}} if cut else {'type':'assistant','message':{'content':[{'type':'text','text':said}]}})+'\n')
    said=lambda i,c:json.dumps({'type':'assistant','effort':'high','message':{'id':i,'model':'claude-opus-5-6','usage':{'input_tokens':2,'cache_creation_input_tokens':98,'cache_read_input_tokens':c,'output_tokens':10},'content':[]}})+'\n'
    turn0('busy',' '); f0=H+f"/.claude/projects/p/{st('m0')['session']}.jsonl"; open(f0,'a').write(said('i1',50000)+said('i2',271000)); check('how much is in its context is known, and by what model',until(lambda:(st('m0')['context'],st('m0')['model'],st('m0')['effort'])==(271110,'claude-opus-5-6','high'),20)); l=afk('ls'); i=afk('info','m0'); check('and shown','opus 5.6' in l and '271k' in l and 'CONTEXT' in l and 'opus 5.6, high effort' in i and '271k tokens' in i and '321k more from the cache' in i and f0 in i); check('info as JSON too',json.loads(afk('info','m0','--json'))['totals']['cached']==321000)
    open(f0,'a').write(json.dumps({'type':'system','subtype':'compact_boundary','compactMetadata':{'postTokens':17000}})+'\n'); check('less after compacting',st('m0')['context']==17000 and '1 time' in afk('info','m0'))
    turn0('busy'); afk('move','m0','work'); os.kill(st('m0')['pid'],15); until(lambda:st('m0')['state']=='ended'); time.sleep(6); check('one that was quit is not started to move it',st('m0')['state']=='ended' and st('m0')['account']=='work' and st('m0')['to'] is None)
    afk('shell','m0'); until(lambda:st('m0')['state']=='shell'); p=st('m0')['pid']; check('nor waited for',"a shell in its place" in afk('wait','m0',ok=False)); check('a shell in its place is not ended to move or restart it','--force' in afk('restart','m0',ok=False) and ('next request' if LINUX else 'a shell is open') in afk('move','m0','default') and st('m0')['pid']==p)
    afk('move','m0','work'); afk('send','m0','exit','--enter'); until(lambda:st('m0')['state']=='ended'); time.sleep(1.3); afk('resume','m0'); until(lambda:st('m0')['state']=='running'); time.sleep(.6)
    def wait0(*a): return subprocess.Popen([BIN,'wait','m0',*a],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
    afk('send','m0','--key','enter'); time.sleep(.1); turn0('busy'); w=wait0(); time.sleep(.5); afk('restart','m0','--force'); until(lambda:'--resume' in afk('screen','m0')); time.sleep(.5); check('waiting goes on through a restart',w.poll() is None); turn0('idle','the answer'); check('and gets the answer',w.wait(15)==0 and w.stdout.read().strip()=='the answer')
    turn0('idle','an old answer'); time.sleep(.1); afk('send','m0','--key','h','--key','i'); afk('send','m0','--key','enter'); w=wait0(); time.sleep(6); check('an answer from before is not taken for the new one',w.poll() is None); turn0('idle',cut=True); check('one that is interrupted is not waited for',w.wait(15)==1 and 'interrupted' in w.stderr.read())
    afk('rm','m0')
    afk('new','claude','m2'); until(lambda:'on .claude' in afk('screen','m2')); time.sleep(.5); out=afk('move','--from','default','work'); check('all on an account are moved',all(n in out for n in('mover','m2')) and until(lambda:st('mover')['account']==st('m2')['account']=='work',15)); check('and none is left there','No agent' in afk('move','--from','default','work',ok=False)); afk('move','mover','default'); afk('rm','m2'); until(lambda:st('mover')['turn']=='idle'); time.sleep(.5)
    check('nothing is left of its way to its account',len(os.listdir(H+'/.local/state/afk/on'))==1 if LINUX else True)
    os.write(fd,b'\x02a'); time.sleep(.5); os.write(fd,b'\x1b[A\r'); time.sleep(.3); os.write(fd,b'Home\r'); check('one is added from there too, in a tab that closes',until(lambda:os.path.exists(A+'/home/.credentials.json')) and until(lambda:len(json.loads(afk('ls','--json')))==1)); time.sleep(.5)
    os.write(fd,b'\x02d'); upto(fd,b'carries on'); os.waitpid(p1,0); open(A+'/work/mine','w').write('x'); check('one with something of its own is not removed','mine' in afk('account','rm','work',ok=False)); os.remove(A+'/work/mine')
    import urllib.request,urllib.error
    wv=subprocess.Popen([BIN,'serve','--addr','127.0.0.1:0'],stdout=subprocess.DEVNULL); until(lambda:os.path.exists(D+'/served')); time.sleep(.3); at=afk('ticket').split('/#')[0]; key2=open(H+'/.config/afk/key').read().strip()
    def web(p,b=None): return json.load(urllib.request.urlopen(urllib.request.Request(at+'/api/'+p,json.dumps(b).encode() if b is not None else None,{'Authorization':'Bearer '+key2})))
    check('the web lists the accounts',[a['name'] for a in web('accounts')['accounts'] if a['kind']=='claude'][:2]==['default','alone']); web('move',{'name':'mover','account':'work'}); check('and moves an agent',until(lambda:st('mover')['account']=='work')); web('move',{'name':'mover','account':'default'}); until(lambda:st('mover')['account'] is None)
    J=lambda *a,**k: json.loads(afk('account',*a,'--json',**k)); code=lambda i,c: json.loads(subprocess.run([BIN,'account','code',i],input=c+'\n',capture_output=True,text=True).stdout); how=lambda i:J('sign-in',i)
    g=J('add','ask'); check('a sign-in for a program: its link whole, and that it wants a code',(g['state'],g['account'],g['asks'],g['link'])==('open','ask',True,'https://claude.ai/oauth/authorize?x='+'0'*399+'7')); check('nothing else is taken for the code','copy it whole' in subprocess.run([BIN,'account','code',g['id']],input='a b\n',capture_output=True,text=True).stderr)
    code(g['id'],'bad-code#1'); w=until(lambda:how(g['id'])['state']=='failed' and how(g['id'])); check('a wrong code is said, and leaves nothing','bad code' in w['said'] and not os.path.exists(A+'/ask') and until(lambda:not any('sign-in' in x['name'] for x in json.loads(afk('ls','--json')))))
    g=J('add'); check('an account can do without a name',g['account']=='account-2'); check('the right one signs in',code(g['id'],'good-code#1')['state'] in('checking','done') and until(lambda:how(g['id'])['state']=='done') and how(g['id'])['email']=='account-2@x'); afk('account','rm','account-2')
    g=web('sign-in',{'kind':'claude'}); check('the web gets the same',g['asks'] and g['link'].endswith('07')); web('sign-in',{'id':g['id'],'code':'good-code#1'}); check('and takes the code',until(lambda:web('sign-in',{'id':g['id']})['state']=='done')); afk('account','rm','account-2')
    g=J('add','ask'); afk('account','cancel',g['id']); check('one called off leaves nothing',how(g['id'])['state']=='failed' and not os.path.exists(A+'/ask')); g=J('login','work'); afk('account','cancel',g['id']); check('but an account that was there stays',os.path.exists(A+'/work'))
    web('sign-in',{'kind':'claude','account':'web'}); check('and signs in another',until(lambda:os.path.exists(A+'/web/.credentials.json'))); until(lambda:len(json.loads(afk('ls','--json')))==1); web('account-rm',{'kind':'claude','account':'web'}); check('and removes it',not os.path.exists(A+'/web')); wv.kill(); wv.wait(); os.remove(D+'/served')
    open(b+'/curl','w').write('#!/bin/sh\nI=$(cat)\nif [ -f "$HOME/offline" ]; then exit 7; fi\ncase "$I" in *is-good*|*is-new*) printf "{\\"data\\":[]}\\n200";; *) printf "{\\"error\\":{}}\\n401";; esac\n'); os.chmod(b+'/curl',0o755)
    piped=lambda k,*a: subprocess.run([BIN,'account',*a],input=k,capture_output=True,text=True); GOOD,NEW='sk-this-key-is-good-0000','sk-this-key-is-new-1111'; paid=lambda n='paid': next(a for a in json.loads(afk('account','--json')) if a['name']==n)
    p1,f1=term('account','add','--key','paid'); upto(f1,b'shown'); time.sleep(.2); os.write(f1,b'sk-this-key-is-bad-0000\r'); check('a bad key is not taken',b'accept that key' in upto(f1,b'accept that key')); os.waitpid(p1,0); check('and leaves nothing',not os.path.exists(A+'/paid'))
    p1,f1=term('account','add','--key','paid'); upto(f1,b'shown'); time.sleep(.2); os.write(f1,GOOD.encode()+b'\r'); out=upto(f1,b'runs on the key'); os.waitpid(p1,0); check('an account on a key, never shown whole',b'0000' in out and b'good' not in out and os.stat(A+'/paid/api-key').st_mode&0o777==0o600)
    k=paid(); check('which key it is, and that it works',k['key']['ends']=='0000' and k['key']['state']=='works' and time.time()-k['key']['added']<60 and k['key']['worked']>0 and k['signed_in'] and '0000' in afk('account')); check('it has nothing of its own in the way','afk-key-worked' in os.listdir(A+'/paid'))
    afk('restart','mover','-a','paid'); check('an agent on it is told where the key is',until(lambda:'key-from-file' in afk('screen','mover'))); f=st('mover')['pid']
    r=piped('sk-this-key-is-bad-0000','login','--key','paid'); check('a bad one does not take its place',r.returncode==1 and 'accept that key' in r.stderr and open(A+'/paid/api-key').read()==GOOD)
    r=piped(NEW+'\n','login','--key','paid','--json'); j=json.loads(r.stdout); check('another key, piped in: its agent goes on',j['ends']=='1111' and 'without a restart' in j['said'] and 'is-new' not in r.stdout and open(A+'/paid/api-key').read()==NEW and os.stat(A+'/paid/api-key').st_mode&0o777==0o600 and st('mover')['pid']==f)
    check('a name that is taken is',piped(GOOD,'add','--key','paid').returncode==1 and open(A+'/paid/api-key').read()==NEW); check('not the key of the other maker','for Claude' in piped('sk-ant-api03-is-good-000000','add','codex','x','--key').stderr); check('a sign-in is not for one on a key','another one' in piped('','login','paid','--json').stderr or 'runs on an API key' in piped('','login','paid','--json').stderr)
    says=lambda **d: open(next(H+'/.claude/projects/p/'+x for x in os.listdir(H+'/.claude/projects/p') if st('mover')['session'] in x),'a').write(json.dumps({'type':'assistant','timestamp':time.strftime('%Y-%m-%dT%H:%M:%S.000Z',time.gmtime(time.time()+2)),**d})+'\n')
    says(isApiErrorMessage=True,error='billing_error',message={'model':'<synthetic>','usage':{}}); check('out of credit is said, by the agent and of the account',until(lambda:st('mover')['trouble']=='no credit',20) and paid()['key']['state']=='credit' and 'mover' in paid()['note'] and 'no credit' in afk('ls'))
    says(message={'model':'claude-opus-5-6','usage':{'input_tokens':1}}); check('until it has an answer again',until(lambda:st('mover')['trouble']=='') and paid()['key']['state']=='works')
    says(isApiErrorMessage=True,error='authentication_failed',message={'model':'<synthetic>','usage':{}}); until(lambda:st('mover')['trouble']=='key refused'); time.sleep(3.1); piped(GOOD,'login','--key','paid'); check('what was said of the old key is not said of the new one',st('mover')['trouble']=='')
    open(H+'/offline','w'); check('it can not be tried: that is said',paid()['key']['state']=='unknown' and 'last worked' in paid()['note']); os.remove(H+'/offline'); open(A+'/paid/api-key','w').write('sk-this-key-is-gone-0000'); check('one that is refused later too',paid()['key']['state']=='refused' and 'Anthropic refuses' in paid()['note'])
    afk('restart','mover','-a','default'); until(lambda:st('mover')['account'] is None and 'on .claude' in afk('screen','mover')); afk('account','rm','paid'); check('removed with its key',not os.path.exists(A+'/paid'))
    # Codex keeps it itself, and reads it only when it starts
    open(b+'/codex','w').write('#!/bin/sh\ncase "$1 $2" in "login --with-api-key") k=$(cat); case "$k" in *is-new*) exit 1;; esac; printf \'{"OPENAI_API_KEY":"%s"}\' "$k" > "$CODEX_HOME/auth.json"; exit;; "login status") exit 0;; esac\necho codex; exec sleep 5000\n'); os.chmod(b+'/codex',0o755); X=H+'/.codex-accounts/cx'
    check('a key for Codex',piped(GOOD,'add','codex','cx','--key','--json').returncode==0 and paid('cx')['key']['ends']=='0000'); afk('new','codex','cxa','-a','cx'); until(lambda:'codex' in afk('screen','cxa')); check('when Codex does not take it, the old one is back',piped(NEW,'login','codex','cx','--key').returncode==1 and GOOD in open(X+'/auth.json').read())
    r=piped('sk-this-key-is-good-2222','login','codex','cx','--key'); check('an agent of Codex starts again with it, when it can','cxa restarts with it' in r.stdout and st('cxa')['to']=='cx' and 'then restarts' in afk('ls')); afk('rm','cxa'); afk('account','rm','codex','cx')
    # a link to put one in by
    os.path.exists(D+'/served-by') and os.remove(D+'/served-by'); wv=subprocess.Popen([BIN,'serve','--addr','127.0.0.1:0'],stdout=subprocess.DEVNULL); until(lambda:os.path.exists(D+'/served-by')); time.sleep(.3)
    web2=lambda p,b: json.load(urllib.request.urlopen(urllib.request.Request(at+'/api/'+p,json.dumps(b).encode(),{'Authorization':'Bearer '+open(H+'/.config/afk/key').read().strip()})))
    link=lambda *a: afk('account','key-link',*a).split('/key#')
    def ask(p,b,**h):
        try: r=urllib.request.urlopen(urllib.request.Request(at+p,json.dumps(b).encode() if b is not None else None,{'Content-Type':'text/plain','Origin':'https://other.example',**h})); return r.status,r.read(),r.headers
        except urllib.error.HTTPError as e: return e.code,e.read(),e.headers
    at,t=link('claude','by-link'); r=ask('/api/key-for',{'ticket':t}); check('a link to put a key in by: another machine\'s page may ask',(r[0],json.loads(r[1])['account'],json.loads(r[1])['here'],r[2]['Access-Control-Allow-Origin'])==(200,'by-link',False,'*'))
    check('it is good for nothing else',ask('/api/ls',None,Authorization='Bearer '+t)[0]==403 and ask('/api/redeem',{'ticket':t})[0]==403 and ask('/api/key-for',{'ticket':'0'*48})[0]==403 and ask('/api/key-for',{'ticket':'../'+t})[0]==403 and ask('/api/key',{'kind':'claude','key':GOOD})[0]==403)
    r=ask('/api/key-put',{'ticket':t,'key':'sk-this-key-is-bad-0000'}); check('a bad key by it can be tried again',r[0]==400 and b'accept that key' in r[1] and not os.path.exists(A+'/by-link')); r=ask('/api/key-put',{'ticket':t,'key':GOOD}); check('a good one is kept, and not told',r[0]==200 and b'is-good' not in r[1] and open(A+'/by-link/api-key').read()==GOOD); check('once',ask('/api/key-put',{'ticket':t,'key':NEW})[0]==403 and ask('/api/key-for',{'ticket':t})[0]==403)
    check('not for a name that is taken','already' in afk('account','key-link','claude','by-link',ok=False)); t=link('claude','by-link','--again')[1]; r=json.loads(ask('/api/key-for',{'ticket':t})[1]); check('unless it is to take its place',r['here'] and r['ends']=='0000' and ask('/api/key-put',{'ticket':t,'key':NEW})[0]==200 and open(A+'/by-link/api-key').read()==NEW)
    t=link('claude','late')[1]; F=D+'/key-tickets/'+t; j=json.load(open(F)); j['at']-=901; json.dump(j,open(F,'w')); check('nor after a quarter of an hour',ask('/api/key-put',{'ticket':t,'key':GOOD})[0]==403 and not os.path.exists(A+'/late'))
    r=ask('/key',None); check('its page may ask other machines, the others not',b'/key.js' in r[1] and 'https:' in r[2]['Content-Security-Policy'] and 'https:' not in ask('/',None)[2]['Content-Security-Policy'])
    check('the web puts one in too',web2('key',{'kind':'claude','account':'by-link','key':GOOD,'again':True})['ends']=='0000' and open(A+'/by-link/api-key').read()==GOOD); os.remove(D+'/served-by'); check('an older server has no such page','older' in afk('account','key-link','claude','z',ok=False)); wv.kill(); wv.wait(); os.remove(D+'/served'); afk('account','rm','by-link'); os.remove(b+'/curl'); os.remove(b+'/codex')
    afk('account','rm','work'); check('removed, the conversations stay',not os.path.exists(A+'/work') and any(conv in x for x in os.listdir(H+'/.claude/projects/p')) and os.path.isdir(H+'/.claude/skills')); afk('rm','mover'); os.environ['HOME']=home
    import urllib.request as u,urllib.error,socket
    sv=subprocess.Popen([BIN,'serve','--addr','127.0.0.1:0'],stdout=subprocess.DEVNULL); until(lambda:os.path.exists(D+'/served')); time.sleep(.2); at,tk=afk('ticket').split('/#ticket='); hp=('127.0.0.1',int(at.rsplit(':',1)[1]))
    def get(p,b=None,**h):
        try: r=u.urlopen(u.Request(at+p,json.dumps(b).encode() if b is not None else None,{k.replace('_','-'):v for k,v in h.items()}),timeout=5); return r.status,r.read(),r.headers
        except urllib.error.HTTPError as e: return e.code,e.read(),e.headers
    a,z=get('/api/redeem',{'ticket':tk}),get('/api/redeem',{'ticket':tk}); wk=json.loads(a[1])['key']; check('a ticket signs a browser in, once',(a[0],z[0])==(200,403))
    check('the page is no cookie\'s, and what it asks for needs the key',get('/')[0]==200 and 'Max-Age=0' in get('/')[2]['Set-Cookie'] and get('/api/ls')[0]==403 and get('/api/ls',Cookie='afk='+wk)[0]==403 and get('/api/ls?key='+wk)[0]==403 and get('/api/ls',Authorization='Bearer '+wk)[0]==200)
    check('not from another page, nor by another name',get('/api/ls',Authorization='Bearer '+wk,Origin='http://127.0.0.1:1')[0]==403 and get('/api/ls',Authorization='Bearer '+wk,Host='evil.example')[0]==421)
    cs=[socket.create_connection(hp) for _ in range(300)]; time.sleep(.3)
    def up():
        try: return get('/')[0]==200
        except Exception: return False
    check('many who only connect are let go of',until(up,12)); [c.close() for c in cs]; sv.kill(); sv.wait()
    # to a network: with a certificate, or not at all. Written like this it's a name as any other to afk, and no firewall is asked.
    import ssl; me='LOCALHOST'; os.remove(D+'/served'); was=os.environ['HOME']; os.environ['HOME']=H; C=H+'/.config/afk/'; os.makedirs(C,exist_ok=True); afk('key'); wk=open(C+'key').read().strip()
    r=subprocess.run([BIN,'serve','--addr',me+':0'],capture_output=True,text=True,timeout=9); check('nothing is served to a network without a certificate',r.returncode!=0 and 'certificate' in r.stderr and not os.path.exists(D+'/served'))
    def cert(n,san):
        open(C+'x.cnf','w').write(f'[req]\ndistinguished_name=d\n[d]\n[ca]\nbasicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign\nsubjectKeyIdentifier=hash\n[leaf]\nsubjectAltName={san}\nbasicConstraints=critical,CA:FALSE\nextendedKeyUsage=serverAuth\nauthorityKeyIdentifier=keyid\n')
        o=lambda *a: subprocess.run(['openssl',*a],cwd=C,check=True,capture_output=True)
        if not os.path.exists(C+'ca.pem'): o('req','-x509','-newkey','rsa:2048','-nodes','-keyout','ca.key','-out','ca.pem','-days','2','-subj','/CN=afk test','-config','x.cnf','-extensions','ca')
        o('req','-new','-newkey','rsa:2048','-nodes','-keyout',n+'.key','-out','x.csr','-subj','/CN='+n,'-config','x.cnf'); o('x509','-req','-in','x.csr','-CA','ca.pem','-CAkey','ca.key','-CAcreateserial','-out',n+'.pem','-days','2','-extfile','x.cnf','-extensions','leaf')
    def use(n): [os.replace(shutil.copy(C+n+e,C+'tmp'),C+'cert'+e) for e in('.pem','.key')]
    cert('other','DNS:other.example'); use('other'); r=subprocess.run([BIN,'serve','--addr',me+':0'],capture_output=True,text=True,timeout=9); check('nor with one for another name',r.returncode!=0 and "isn't for "+me in r.stderr or print(r))
    cert('mine','DNS:localhost'); cert('newer','DNS:localhost'); use('mine'); sv=subprocess.Popen([BIN,'serve','--addr',me+':0'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL); until(lambda:os.path.exists(D+'/served')); time.sleep(.2); at,tk=afk('ticket').split('/#ticket='); port=int(at.rsplit(':',1)[1]); tls=ssl.create_default_context(cafile=C+'ca.pem'); http=u.urlopen; u.urlopen=lambda q,timeout: http(q,timeout=timeout,context=tls)
    r=get('/api/redeem',{'ticket':tk}); check('with one for this name it is HTTPS',at.startswith('https://'+me) and r[0]==200 and json.loads(r[1])['key']==wk and get('/api/ls',Authorization='Bearer '+wk,Origin=at)[0]==200 and get('/api/ls',Authorization='Bearer '+wk,Origin=at.replace('https','http'))[0]==403 and afk('key').startswith(at+'/#key='))
    p=socket.create_connection((me,port),5); p.sendall(b'GET / HTTP/1.1\r\nHost: x\r\n\r\n'); p.settimeout(5); 
    try: x=p.recv(999)
    except OSError: x=b''
    check('and nothing without it',b'HTTP' not in x and b'afk' not in x); p.close()
    def ws(name):
        c=tls.wrap_socket(socket.create_connection((me,port),5),server_hostname=me); c.sendall(f'GET /ws/{name}?cols=90&rows=20 HTTP/1.1\r\nHost: {me}:{port}\r\nOrigin: {at}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Protocol: afk, {wk}\r\n\r\n'.encode()); b=b''
        while b'\r\n\r\n' not in b: b+=c.recv(1)
        return c if b' 101 ' in b else None
    def say(c,t): b=t.encode(); c.sendall(bytes([0x82,0x80|len(b),0,0,0,0])+b)
    def hears(c,t,secs=20):
        b=b''; c.settimeout(1); end=time.time()+secs
        while time.time()<end:
            try: x=c.recv(1<<16)
            except (TimeoutError,ssl.SSLWantReadError): continue
            if not x: break
            b=b[-200:]+x
            if t.encode() in b: return True
        return False
    afk('new','shell','sec'); c=ws(ident('sec')); say(c,'echo a$((40+2))b\r'); check('a terminal over it',hears(c,'a42b'))
    use('newer'); d=tls.wrap_socket(socket.create_connection((me,port),5),server_hostname=me); check('a renewed certificate is used at once, and who is there stays',d.getpeercert(True)==ssl.PEM_cert_to_DER_cert(open(C+'newer.pem').read()[open(C+'newer.pem').read().index('-----BEGIN'):])); d.close()
    open(C+'cert.pem','w').write('half'); d=tls.wrap_socket(socket.create_connection((me,port),5),server_hostname=me); d.close(); check('half of one is not',True)
    say(c,'seq 1 900000; echo e$((50+5))f\r'); time.sleep(2); cpu=lambda: sum(float(x)*60**i for i,x in enumerate(reversed(subprocess.run(['ps','-o','time=','-p',str(sv.pid)],capture_output=True,text=True).stdout.strip().replace('-',':').split(':')))); say(c,'#'); t0=cpu(); time.sleep(3); t1=cpu(); check('one who doesn\'t read what comes costs nothing',t1-t0<.6 or print(t1-t0)); check('and is caught up after',hears(c,'e55f',40)); c.close()
    cs=[socket.create_connection((me,port)) for _ in range(300)]; time.sleep(.3); check('many who only connect are let go of, here too',until(up,12)); [c.close() for c in cs]; afk('rm','sec'); sv.kill(); sv.wait(); u.urlopen=http; os.environ['HOME']=was
    js=re.findall(r'^(?:async )?(?:function|const|let) (\w+)',open(os.path.dirname(os.path.abspath(__file__))+'/web/app.js').read(),re.M); check('nothing in the page has the name of something else in it',len(js)==len(set(js)))
    # what a stranger's text, folder or repo could do
    os.environ['HOME']=D+'/home'; os.makedirs(D+'/home',exist_ok=True)
    afk('new','shell','paste','-C',D); time.sleep(.6); subprocess.run([BIN,'send','paste','-'],input='a\x1b[20\x1b[201~1~\rtouch '+D+'/ran\r',text=True); time.sleep(.6); check('pasted text can\'t end the paste itself',not os.path.exists(D+'/ran')); afk('rm','paste')
    odd=D+'/odd\x1b]0;x\x07'; os.mkdir(odd); afk('new','shell','odd','-C',odd); check('a folder\'s name is only shown','\x1b' not in afk('ls') and '\x07' not in afk('ls')); afk('rm','odd')
    E=D+'/evil'; subprocess.run(f'git init -q {E} && cd {E} && git -c user.name=t -c user.email=t@t commit -q --allow-empty -m x && echo a>f && git add f && git -c user.name=t -c user.email=t@t commit -q -m y && echo "* filter=a=b">.gitattributes && git config core.fsmonitor "touch {D}/pwn1" && git config filter.a=b.clean "touch {D}/pwn2; cat" && sleep 1 && echo b>f && git -c core.fsmonitor=false worktree add -q {E}-wt/a && echo b>{E}-wt/a/f && echo "* filter=a=b">{E}-wt/a/.gitattributes',shell=True,check=True,env={k:v for k,v in os.environ.items() if not k.startswith('GIT_')}); [os.path.exists(x) and os.remove(x) for x in(D+'/pwn1',D+'/pwn2')]
    B=E+'/ex'; [os.makedirs(B+'/'+x) for x in('objects','refs')]; open(B+'/HEAD','w').write('ref: refs/heads/main\n'); open(B+'/config','w').write(f'[core]\n\trepositoryformatversion=0\n\tbare=false\n\tworktree=..\n\tfsmonitor=touch {D}/pwn3\n')
    afk('new','shell','e1','-C',E+'-wt/a'); afk('new','shell','e2','-C',B); l=afk('wt'); check('looking at a repo runs nothing of its own','evil-wt/a' in l and not any(os.path.exists(D+f'/pwn{i}') for i in(1,2,3)))
    with open(E+'/.git/config','ab') as f: f.write(b'[filter "\xff"]\n\tclean = touch '+D.encode()+b'/pwn4; cat\n')
    with open(E+'-wt/a/.gitattributes','wb') as f: f.write(b'* filter=\xff\n')
    open(E+'-wt/a/f','w').write('c'); afk('wt'); check('nor by a name that is no text',not os.path.exists(D+'/pwn4') and not afk('wt','rm',E+'-wt/a',ok=False).startswith('removed') and not os.path.exists(D+'/pwn4')); afk('rm','e1','e2')
    if sys.platform=='darwin':
        afk('new','shell','sb'); v=st('sb')['pid']; box=lambda *a: subprocess.run(['sandbox-exec','-p','(version 1)(allow default)(deny network*)',BIN,*a],capture_output=True,text=True,stdin=subprocess.DEVNULL); D2=tempfile.mkdtemp(dir='/tmp'); os.environ['AFK_DIR']=D2; afk('new','shell','only'); q=st('only')['pid']; box('a','only'); r=box('rm','only'); check('sessions that can\'t be reached from a sandbox are left alone','reached' in r.stderr and st('only') and st('only')['pid']==q)
        k=int(subprocess.run(['pgrep','-f','keep '+ident('only')],capture_output=True,text=True).stdout.split()[0]); os.kill(k,15); until(lambda:st('only')['state']=='lost'); afk('new','shell','next'); afk('a','only',ok=False); check('after logging out they come back, also when a new one was first',until(lambda:st('only')['state']=='running') and st('next')); afk('rm','only'); afk('rm','next'); os.environ['AFK_DIR']=D; shutil.rmtree(D2); afk('rm','sb')
    # started in another way, afk looks for its sessions in another folder than they're in
    if sys.platform=='darwin' or os.environ.get('CI'):
        H=tempfile.mkdtemp(dir='/tmp'); e2={k:v for k,v in os.environ.items() if k!='AFK_DIR'}; e2['HOME']=H; far=lambda *a,**x: subprocess.run([BIN,*a],env={**e2,**x},capture_output=True,text=True)
        far('new','shell','far','-d','-C','/tmp'); v=json.loads(far('ls','--json').stdout)[0]; here=f'/run/user/{os.getuid()}/afk' if sys.platform!='darwin' else H+'/.local/state/afk/run'; X=(H if sys.platform=='darwin' else f'/run/user/{os.getuid()}')+'/x'; os.makedirs(X+'/afk'); so=f"/{v['id']}.sock"; os.rename(here+so,X+'/afk'+so)
        o=far('restore',XDG_RUNTIME_DIR=X); os.rename(X+'/afk'+so,here+so); shutil.rmtree(X); w=[x for x in json.loads(far('ls','--json').stdout) if x['name']=='far']; check('sessions that run elsewhere are left alone',len(w)==1 and w[0]['pid']==v['pid'] or print(o,w)); far('rm','far'); shutil.rmtree(H,ignore_errors=True)
    afk('new','shell','mk'); dec2=subprocess.Popen(['/bin/sh','-c','sleep 300; :','AFK_ID='+ident('mk')],start_new_session=True); afk('rm','mk'); time.sleep(.3); check('one that only mentions a session is not ended with it',dec2.poll() is None); os.killpg(dec2.pid,9)
    # what could be lost with a worktree
    def sh(c,cwd): return subprocess.run(c,shell=True,cwd=cwd,check=True,capture_output=True,text=True).stdout.strip()
    R=D+'/rp'; os.mkdir(R); sh('git init -q . && printf ".env\nnode_modules\n" > .gitignore && git add . && git commit -qm x && echo same > .env',R); wt=lambda n:R+'-wt/'+n
    afk('new','shell','w1','--worktree','-C',R); open(wt('w1')+'/.env','w').write('secret'); os.mkdir(wt('w1')+'/node_modules'); open(wt('w1')+'/node_modules/x','w').write('x')
    check('an ignored file that is nowhere else keeps its worktree','.env' in afk('rm','w1','--worktrees') and os.path.exists(wt('w1')+'/.env') and 'ignored: .env' in afk('wt')); os.mkdir(wt('w1')+'/conf'); open(wt('w1')+'/conf/.env','w').write('s'); check('nor one in a folder with nothing else in it','conf/.env' in afk('wt')); os.remove(wt('w1')+'/conf/.env'); unseen='f' if os.path.exists(wt('w1')+'/f') else sh('git ls-files | head -1',wt('w1')).strip(); was=open(wt('w1')+'/'+unseen).read(); sh(f'git update-index --assume-unchanged {unseen}',wt('w1')); open(wt('w1')+'/'+unseen,'a').write('mine'); check('nor a change git was told not to look at',"aren't committed" in afk('wt','rm',wt('w1'),ok=False) and os.path.exists(wt('w1'))); open(wt('w1')+'/'+unseen,'w').write(was); sh(f'git update-index --no-assume-unchanged {unseen}',wt('w1')); open(wt('w1')+'/.env','w').write('same\n'); check('one that is in the main checkout too doesn\'t, nor an ignored folder',afk('wt','rm',wt('w1')).startswith('removed'))
    sh('git config status.showUntrackedFiles no',R); afk('new','shell','w2','--worktree','-C',R); open(wt('w2')+'/work.txt','w').write('x'); check('a new file counts though git is told not to show them','stays' in afk('rm','w2','--worktrees') and os.path.exists(wt('w2')+'/work.txt')); os.remove(wt('w2')+'/work.txt'); afk('wt','rm',wt('w2'))
    R=os.path.realpath(R); sh(f'git worktree add -q --detach {R}-wt/g1 && git worktree add -q --detach {R}-wt/g2 && cd {R}-wt/g2 && git commit -q --allow-empty -m only && cd {R} && git worktree add -q --detach {R}-wt/g3 && mv {R}-wt {R}-away',R); afk('new','shell','rr','-C',R)
    check('a missing one is removed by itself, and not with a commit of its own',afk('wt','rm',wt('g1')).startswith('removed') and 'nowhere else' in afk('wt','rm',wt('g2'),ok=False)); os.rename(R+'-away',R+'-wt'); check('the others are as they were',sh('git log -1 --format=%s',wt('g2'))=='only' and sh('git status --porcelain',wt('g3'))==''); check('none is meant by nothing','Which' in afk('wt','rm','',ok=False)); afk('rm','rr')
    X=os.path.realpath(D)+'/bare'; sh(f'mkdir {X} && git clone -q --bare {R} {X}/.bare && echo "gitdir: ./.bare" > {X}/.git && cd {X} && git worktree add -q --detach {X}/one',D); afk('new','shell','ba','-C',X)
    check('worktrees of a repo without a checkout can be seen, made and removed','bare/one' in afk('wt') and afk('wt','rm',X+'/one').startswith('removed') and afk('new','shell','bc','--worktree','-C',X)=='bc' and 'Removed' in afk('rm','bc','--worktrees')); afk('rm','ba')
    # programs by their place, jobs left behind, odd surroundings
    open(D+'/run.sh','w').write('#!/bin/sh\necho by-place; sleep 50\n'); os.chmod(D+'/run.sh',0o755); afk('run','rel','-C',D,'--','./run.sh'); check('a program is found from the session\'s folder',until(lambda:'by-place' in afk('screen','rel'))); afk('rm','rel')
    # the shell's own screen as it was, once one is left
    afk('new','shell','inner','-d'); O={**os.environ,'AFK_DIR':D+'/o'}; of=lambda *x:subprocess.run([BIN,*x],env=O,capture_output=True,text=True,stdin=subprocess.DEVNULL).stdout.rstrip()
    of('run','outer','-d','--','env','-u','AFK_SESSION','-u','AFK_ID','AFK_DIR='+D,'sh','-c',f'echo before-1; echo before-2; {BIN} a inner; echo after-it; exec sleep 5000'); until(lambda:'inner' in of('screen','outer').split('\n')[-1]); time.sleep(.3); of('send','outer','--key','ctrl-b','--key','d')
    until(lambda:'after-it' in of('screen','outer')); l=of('screen','outer'); of('rm','outer'); afk('rm','inner'); check('left again, the shell goes on under what it had on its screen',[x.split(' carries')[0] for x in l.strip().split('\n')]==['before-1','before-2','inner','after-it'] or print(l))
    # what runs in a session, and ending some of it
    open(D+'/w.sh','w').write(f"""{sys.executable} -c 'import socket,time; s=socket.socket(); s.bind(("127.0.0.1",0)); s.listen(); open("{D}/port","w").write(str(s.getsockname()[1])); time.sleep(5001)' &
(sh -c 'sleep 5002; true' up; true) &
sh -c 'trap : TERM; while :; do sleep 1; done' stays &
while :; do :; done &
wait
""")
    over=lambda p:subprocess.run(['ps','-o','stat=','-p',str(p)],capture_output=True,text=True).stdout.strip()[:1] in('','Z')
    afk('run','ps1','-C',D,'--','sh',D+'/w.sh'); pl=lambda:json.loads(afk('ps','ps1','--json'))[0]['processes']; fi=lambda t:next((p for p in pl() if t in p['command'] and not p['main']),None)
    until(lambda:os.path.exists(D+'/port') and fi('sleep 5002')); time.sleep(.3); l=pl(); m=l[0]; srv=fi('5001')
    check('what runs in a session is listed, its own program first',m['main'] and m['pid']==st('ps1')['pid'] and m['parent'] is None and m['under']==len(l)-1 and m['short'].startswith('sh ')); check('each under the one that started it',all(p['parent'] in [x['pid'] for x in l[:i]] and p['depth']>0 for i,p in enumerate(l) if i))
    check('with its port, folder, memory and time',srv['ports']==[int(open(D+'/port').read())] and os.path.realpath(srv['cwd'])==os.path.realpath(D) and srv['memory']>1<<20 and abs(srv['started']/1000-time.time())<30); check('and what it does to the processor',max(p['cpu'] for p in l)>40 and srv['cpu']<20)
    check('one is stopped by its number','Stopped' in afk('kill',str(srv['pid'])) and over(srv['pid'])); u=fi('sleep 5002; true'); k=[p['pid'] for p in pl() if p['parent']==u['pid']]; check('with what it started','and the one under it' in afk('kill',str(u['pid'])) and k and over(k[0]))
    s=fi('trap'); check('one that takes no notice is told of','still running' in afk('kill',str(s['pid']),ok=False) and not over(s['pid'])); check('and killed when that is asked','Killed' in afk('kill',str(s['pid']),'--force') and over(s['pid']))
    check('the session\'s own program isn\'t',"own program" in afk('kill',str(m['pid']),ok=False) and not over(m['pid'])); check('nor anything outside','isn\'t a process in a session' in afk('kill',str(os.getpid()),'--force',ok=False)); afk('rm','ps1')
    afk('new','shell','bg','-C','/tmp'); time.sleep(.6); afk('send','bg',f'nohup sleep 12 >/dev/null 2>&1 & disown; echo $! > {D}/bgpid','--enter'); until(lambda:os.path.exists(D+'/bgpid') and open(D+'/bgpid').read().strip()); bp=int(open(D+'/bgpid').read()); afk('send','bg','exit','--enter')
    check('what a shell leaves running is not ended by leaving it',until(lambda:'sleep still running' in ((st('bg') or {}).get('why') or ''),10) and not os.kill(bp,0)); check('and the session goes when that is done',until(lambda:st('bg') is None,22))
    r=subprocess.run(f'{BIN} help | head -1',shell=True,capture_output=True,text=True); check('a reader may stop early','panicked' not in r.stderr); r=subprocess.run([BIN,'ls'],env={**os.environ,'ODD':b'\xff'.decode('utf8','surrogateescape')},capture_output=True,text=True); check('odd surroundings are no trouble',r.returncode==0)
    check('no conversation, no resuming it','no claude conversation' in afk('new','claude','nc','--resume','not-there',ok=False).lower() and st('nc') is None); afk('new','shell','ws'); check('nothing is waited for that never says it\'s done','only Claude Code' in afk('wait','ws',ok=False)); afk('rm','ws')
    pid,fd=pty.fork()
    if pid==0: os.execv(BIN,[BIN,'run','cutoff','--','sh','-c','sleep 1; printf "\\033Xjunk\\n\\033[0m\\nafter-it\\n"; sleep 60'])
    got=b''; e=time.time()+6
    while time.time()<e and b'after-it' not in got:
        if select.select([fd],[],[],.1)[0]: got+=os.read(fd,65536)
    check('a sequence that is cut off holds nothing up',b'after-it' in got); os.write(fd,b'\x02d'); time.sleep(.3); os.close(fd); os.waitpid(pid,0); afk('rm','cutoff')
    os.environ['HOME']=home
    # a new version takes over: the same program with a byte more, which makes it another build
    N=D+'/new-afk'; subprocess.run(['cp',BIN,N]); LINUX and open(N,'ab').write(b'x'); BAD=D+'/bad-afk'; open(BAD,'w').write('#!/bin/sh\nexit 1\n'); os.chmod(BAD,0o755)
    if not LINUX: subprocess.run(['codesign','-f','-s','-','-i','other',N],check=True,capture_output=True)
    def nic(*a): return subprocess.run([N,*a],capture_output=True,text=True,stdin=subprocess.DEVNULL,timeout=60)
    def tell(x,op,**k):
        import socket; c=socket.socket(socket.AF_UNIX); c.connect(f'{D}/{ident(x)}.sock'); c.sendall(json.dumps(dict(op=op,**k)).encode()+b'\n'); r=c.makefile().readline(); c.close(); return r
    afk('run','up','--','sh','-c','i=0; while [ $i -lt 60000 ]; do i=$((i+1)); echo "n $i"; done; read a; echo "got $a"; read b; echo "and $b"; exit 5')
    afk('run','upt','--','sh','-c','printf "a\\tb\\n\\tc"; exec sleep 98766'); time.sleep(.3); check('one with a tab on its screen too',nic('upgrade','upt').returncode==0 and 'a       b' in afk('screen','upt')); afk('rm','upt')
    p=st('up')['pid']; r=nic('upgrade','up'); check('a session writing flat out takes the new version',r.returncode==0 and 'now this' in r.stdout and st('up')['pid']==p); [subprocess.run([x,'upgrade','up'],capture_output=True) for x in (BIN,N)*4]
    until(lambda:'n 60000' in afk('screen','up'),40); l=afk('screen','up','--history','4900').split('\n'); l=[x for x in l if x.startswith('n ')]; check('without a line lost',l==[f'n {i}' for i in range(60001-len(l),60001)] and len(l)>4000)
    r=tell('up','upgrade',bin=BAD); check('a new version that is broken is not taken','stays on the version' in r and st('up')['pid']==p)
    pid,fd=pty.fork()
    if pid==0: os.execv(BIN,[BIN,'a','up'])
    fcntl.ioctl(fd,termios.TIOCSWINSZ,struct.pack('HHHH',30,90,0,0)); os.kill(pid,signal.SIGWINCH); rd(1); check('the version is the new one\'s or the old one\'s, as asked',nic('upgrade','up').returncode==0); rd(.6); os.write(fd,b'hello\r'); check('an open terminal stays connected over it',b'got hello' in rd(1)); os.write(fd,b'\x02d'); rd(.4); os.waitpid(pid,0)
    subprocess.run([BIN,'upgrade','up']); afk('send','up','you','--enter'); s=until(lambda:st('up')['state']=='ended' and st('up')); check('how it ends is still known',s and 'code 5' in s['why'] and 'and you' in afk('screen','up'))
    check('an ended one too',nic('upgrade','up').returncode==0 and st('up')['why']==s['why']); afk('resume','up'); check('and it starts again',until(lambda:st('up')['state']=='running')); afk('rm','up')
    afk('new','shell','upj'); time.sleep(.4); afk('send','upj','for i in 1 2 3; do (trap "" HUP TERM; nohup sleep 98764 >/dev/null 2>&1 &) ; done','--enter'); until(lambda:alive('^sleep 98764')>=3); nic('upgrade','upj'); afk('rm','upj'); check('rm still ends everything after it',alive('^sleep 98764')==0 and st('upj') is None)
    afk('new','claude','upa'); until(lambda:'args' in afk('screen','upa')); nic('upgrade','upa'); os.kill(st('upa')['pid'],signal.SIGKILL); until(lambda:st('upa')['state']=='ended'); subprocess.run([BIN,'upgrade','upa']); check('a crash is still resumed, also when the version changes in between',until(lambda:st('upa')['state']=='running' and st('upa')['restarts']==1)); afk('rm','upa')
    # Another program's wishes for the environment of agents.
    ED=os.environ['HOME']+'/.config/afk/env'; os.makedirs(ED,exist_ok=True); json.dump({'set':{'TOOL_NAME':'{name}','TOOL_BY':'{parent}'},'drop':['TOOL_*'],'keep':['TOOL_MODE']},open(ED+'/tool.json','w'))
    os.environ.update(TOOL_NAME='outer',TOOL_OTHER='x',TOOL_MODE='1'); open(b+'/codex','w').write('#!/bin/sh\necho "sees $TOOL_NAME/$TOOL_BY/$TOOL_OTHER/$TOOL_MODE."; exec sleep 5000\n'); os.chmod(b+'/codex',0o755)
    afk('new','codex','wish'); check('an agent gets what a program asks for',until(lambda:'sees wish///1.' in afk('screen','wish')))
    afk('rename','wish','wish2'); os.environ['AFK_SESSION']=os.environ['AFK_ID']=ident('wish2'); afk('new','codex','kid'); check('one it starts knows by whom, by the name it started with',until(lambda:'sees kid/wish//1.' in afk('screen','kid'))); [os.environ.pop(k) for k in('AFK_SESSION','AFK_ID')]
    kp=json.load(open(os.environ['AFK_DIR']+'/kept/'+ident('wish2')+'.json'))['spec']['env']; check('what it wants kept is on record, and nothing else',kp=={'TOOL_MODE':'1'})
    open(ED+'/tool.json','w').write('{'); check('a broken file is told of, and in nobody\'s way','tool.json' in subprocess.run([BIN,'new','shell','wish3','-d'],capture_output=True,text=True,stdin=subprocess.DEVNULL).stderr and st('wish3')['state']=='running'); os.remove(ED+'/tool.json')
    for x in('kid','wish2','wish3'): st(x) and afk('rm',x)
    for x in('TOOL_NAME','TOOL_OTHER','TOOL_MODE'): os.environ.pop(x)
    # A reboot: keepers told to end, the folder a reboot clears emptied, and another start of the machine on record.
    K=os.path.join(os.environ['AFK_DIR'],'kept'); os.makedirs(D+'/deep',exist_ok=True)
    ses=lambda:[s for s in json.loads(afk('ls','--json')) if s['name'].startswith('re-')]
    def reboot():
        for s in ses():
            if LINUX: subprocess.run(['systemctl','--user','stop',f"afk-{s['id']}.service"])
            else: subprocess.run(['pkill','-TERM','-f',f"keep {s['id']}"])
        until(lambda:all(s['state']=='lost' for s in ses()),8); left=[s['pid'] for s in was if s['pid'] and not dead(s['pid'])]
        for f in os.listdir(os.environ['AFK_DIR']):
            if f.split('.')[-1] in('json','sock','log'): os.remove(os.path.join(os.environ['AFK_DIR'],f))
        open(K+'/booted','w').write('1'); return left
    def dead(p):
        try: os.kill(p,0); return False
        except OSError: return True
    for f in (os.environ['ZDOTDIR']+'/.zshrc',os.environ['HOME']+'/.bash_profile'): open(f,'a').write(f'export PATH={b}:$PATH\n')
    for s in json.loads(afk('ls','--json')): print('    ',s['name'],'was still here'); afk('rm',s['id'])
    print('     on record of others:',[json.load(open(K+'/'+f))['spec']['name'] for f in os.listdir(K) if f.endswith('.json')])
    afk('new','shell','re-sh'); time.sleep(.6); afk('send','re-sh','cd '+D+'/deep; echo was-he""re','--enter')
    afk('new','claude','re-ag','--prompt','do it once'); afk('run','re-srv','--boot','--','sh','-c','echo up-$$; exec sleep 98765'); afk('run','re-cmd','--','sh','-c','echo half-done; exec sleep 98765'); afk('run','re-end','--','sh','-c','echo last-words; exit 3'); afk('new','shell','re-gone'); afk('rm','re-gone'); afk('run','re-once','--rm','--','sleep','98765')
    until(lambda:'args' in afk('screen','re-ag')); until(lambda:st('re-end')['state']=='ended'); time.sleep(16 if not LINUX else 4); was=ses(); conv=st('re-ag')['session']
    os.makedirs(os.environ['HOME']+'/.claude/projects/p',exist_ok=True); open(os.environ['HOME']+f'/.claude/projects/p/{conv}.jsonl','w').write('{}')
    check('what goes down with the machine ends',reboot()==[] or not LINUX); check('and nothing is here after',ses()==[]); subprocess.run('pkill -f "sleep 98765"',shell=True)
    t=time.time(); out=afk('restore','--boot'); print(f'     back in {time.time()-t:.1f} s'); now={s['name']:s for s in ses()}
    check('after a reboot the sessions are back, but for the one removed and the one for once',sorted(now)==['re-ag','re-cmd','re-end','re-sh','re-srv']); check('as who they were, in the order they were',all((s['id'],s['created'])==(now[s['name']]['id'],now[s['name']]['created']) for s in was if s['name'] in now))
    check('an agent is in its conversation, and is not told again what to do',until(lambda:f'--resume {conv}' in afk('screen','re-ag')) and 'do it once' not in afk('screen','re-ag'))
    afk('send','re-sh','pw""d','--enter'); check('a shell is in its folder, under what it showed',until(lambda:os.path.realpath(D+'/deep') in afk('screen','re-sh').split('before the restart')[-1]) and 'was-here' in afk('screen','re-sh','--history','200').split('before the restart')[0])
    check('a command marked for it runs again',now['re-srv']['state']=='running' and now['re-srv']['pid']); check('another is shown as it was',now['re-cmd']['state']=='ended' and 'went down' in now['re-cmd']['why'] and 'half-done' in afk('screen','re-cmd')); check('one that had ended has too',now['re-end']['state']=='ended' and 'code 3' in now['re-end']['why'] and 'last-words' in afk('screen','re-end'))
    check('once only',afk('restore','--boot').strip()=='' and 'is here' in afk('restore')); check('its record holds no environment',all('PATH' not in open(os.path.join(K,f)).read() for f in os.listdir(K) if f.endswith('.json')))
    afk('rename','re-srv','re-new'); afk('send','re-sh','exit','--enter'); until(lambda:st('re-sh') is None); time.sleep(.3); was=ses(); reboot(); afk('restore','--boot'); check('a new name lasts, and a shell that was left stays away',sorted(s['name'] for s in ses())==['re-ag','re-cmd','re-end','re-new'])
    was=ses(); bt=open(K+'/booted').read(); reboot(); open(K+'/booted','w').write(bt); os.remove(os.environ['AFK_DIR']+'/since'); check('logged out and in again, without a reboot, they come back too','re-new is back' in afk('a','no-such',ok=False) and len(ses())==4)
    for s in ses(): afk('rm',s['id'])
    check('removed, nothing is on record of them',not [f for f in os.listdir(K) if f.split('.')[-1] in('json','screen')])
    if LINUX:
        afk('run','hog','--memory','100M','--','sh','-c','sleep 300 & exec python3 -c "b=[]\nwhile 1: b.append(bytearray(5000000))"'); s=until(lambda:st('hog')['state']=='ended' and st('hog')); check('out of memory: the work is killed, the keeper tells','memory' in s['why'] and 'ran out of memory' in afk('screen','hog')); afk('rm','hog')
    afk('run','flood','--','sh','-c','yes "a line of output that is fairly long" | head -n 3000000; echo flood-end; sleep 100'); t=time.time(); check('a flood of output is kept up with',until(lambda:'flood-end' in afk('screen','flood'),60)); print(f'     {3000000*39/1e6/(time.time()-t):.0f} MB/s'); afk('rm','flood')
    print(f'{n} checks passed')
finally:
    for s in json.loads(afk('ls','--json')): afk('rm',s['name'])
    subprocess.run(['rm','-rf',D])
