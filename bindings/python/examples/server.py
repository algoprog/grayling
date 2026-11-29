"""A web page with a text box that suggests as you type (a grey word after the cursor; Tab takes it): http://127.0.0.1:8765

    python server.py [release folder]       # offline: the page has a tiny script of its own, nothing from the web
"""
import json, os, sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from grayling import Engine, download

PAGE = b"""<!doctype html><meta charset=utf-8><title>Grayling</title><style>
body{background:#14161a;color:#e6e6e6;font:18px/1.5 system-ui;margin:2rem auto;max-width:42rem}
.box{position:relative;height:12rem}.box>*{position:absolute;inset:0;margin:0;padding:.6rem;font:inherit;border:1px solid #444;border-radius:6px;box-sizing:border-box;white-space:pre-wrap;overflow:auto}
#ghost{color:transparent;pointer-events:none}#ghost b{color:#7c828c;font-weight:400}textarea{background:none;color:inherit;resize:none}</style>
<h2>Type here</h2><div class=box><div id=ghost></div><textarea id=t autofocus></textarea></div>
<p id=note style="color:#7c828c">Tab takes the grey word. Everything stays on this computer.</p>
<script>
const t=document.getElementById('t'),g=document.getElementById('ghost');let sug='',seq=0;
const esc=s=>s.replace(/[&<>]/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;'}[c]));
function draw(){const i=t.selectionStart;g.innerHTML=esc(t.value.slice(0,i))+'<b>'+esc(sug)+'</b>'+esc(t.value.slice(i))}
async function ask(){const my=++seq,i=t.selectionStart;sug='';draw();
 const r=await (await fetch('/suggest',{method:'POST',body:JSON.stringify({text:t.value.slice(0,i),after:t.value.slice(i)})})).json();
 if(my==seq&&r.show){sug=r.word+(r.show_next&&!t.value.slice(i)?r.next:'');draw()}}
t.addEventListener('input',ask);t.addEventListener('click',ask);t.addEventListener('keyup',e=>{if(e.key.startsWith('Arrow'))ask()});t.addEventListener('scroll',()=>g.scrollTop=t.scrollTop);
t.addEventListener('keydown',e=>{if(e.key==='Tab'&&sug){e.preventDefault();const i=t.selectionStart;t.setRangeText(sug,i,i,'end');sug='';ask()}else if(e.key==='Escape'){sug='';draw()}});
</script>"""

engine = Engine.load(sys.argv[1] if len(sys.argv) > 1 else os.environ.get("GRAYLING_MODEL_DIR") or download())

class Handler(BaseHTTPRequestHandler):
    def reply(self, body, kind):
        self.send_response(200); self.send_header("Content-Type", kind); self.send_header("Content-Length", str(len(body))); self.end_headers(); self.wfile.write(body)
    def do_GET(self):
        self.reply(PAGE, "text/html; charset=utf-8")
    def do_POST(self):
        asked = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.reply(json.dumps(engine.suggest(asked, precision=0.3)).encode(), "application/json")
    def log_message(self, *args): pass

print("http://127.0.0.1:8765"); ThreadingHTTPServer(("127.0.0.1", 8765), Handler).serve_forever()
