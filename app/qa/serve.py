"""用假資料在瀏覽器看面板：python app/qa/serve.py，再開 http://localhost:5179/?s=playing"""
import http.server, pathlib
UI = pathlib.Path(__file__).parent.parent / "ui"
MOCK = (pathlib.Path(__file__).parent / "mock.js").read_text(encoding="utf-8")

class H(http.server.SimpleHTTPRequestHandler):
    def __init__(self, *a): super().__init__(*a, directory=str(UI))
    def end_headers(self):
        self.send_header("Cache-Control", "no-store"); super().end_headers()
    def do_GET(self):
        if self.path.split("?")[0] == "/":
            b = (UI / "index.html").read_text(encoding="utf-8").replace('<script src="app.js">', f"<script>{MOCK}</script><script src=\"app.js\">").encode()
            self.send_response(200); self.send_header("Content-Type", "text/html; charset=utf-8"); self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)
        else: super().do_GET()

http.server.ThreadingHTTPServer(("127.0.0.1", 5179), H).serve_forever()
