"""usage: python3 redirect_server.py <port> <target-url>   answer every GET with a redirect to <target-url>"""
import sys
from http.server import BaseHTTPRequestHandler, HTTPServer

PORT, TARGET = int(sys.argv[1]), sys.argv[2]


class Redirect(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(302)
        self.send_header("Location", TARGET)
        self.end_headers()

    def log_message(self, *args):
        pass


HTTPServer(("127.0.0.1", PORT), Redirect).serve_forever()
