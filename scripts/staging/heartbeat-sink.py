# The heartbeat endpoint for a staging run: logs every push the cell manager makes (its kind and query) with the time,
# so a run can show whether a failure raised the heartbeat that alerts in production (Gatus there).
import sys
from datetime import datetime, timezone
from http.server import BaseHTTPRequestHandler, HTTPServer


class Sink(BaseHTTPRequestHandler):
    def do_POST(self):
        print(datetime.now(timezone.utc).strftime("%H:%M:%S"), self.path, flush=True)
        self.send_response(200)
        self.end_headers()

    def log_message(self, *args):
        pass


HTTPServer(("0.0.0.0", int(sys.argv[1])), Sink).serve_forever()
