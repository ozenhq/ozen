# Run: uv run --with numpy python -m unittest worker/test_ozen_worker.py   (no model is loaded: decode is stubbed)
import http.client, importlib.util, pathlib, sys, threading, types, unittest
from http.server import HTTPServer
from unittest import mock

sys.modules.setdefault("faster_whisper", types.SimpleNamespace(WhisperModel=object))
_spec = importlib.util.spec_from_file_location("ozen_worker", pathlib.Path(__file__).with_name("ozen_worker.py"))
w = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(w)


class Answers(unittest.TestCase):
    def setUp(self):
        self.server = HTTPServer(("127.0.0.1", 0), w.Handler)
        self.server.key = "k1"
        self.server.model = None
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.port = self.server.server_address[1]

    def tearDown(self):
        self.server.shutdown()
        self.server.server_close()

    def post(self, headers, body=b"\0\0\0\0", path="/decode"):
        c = http.client.HTTPConnection("127.0.0.1", self.port, timeout=5)
        c.request("POST", path, body=body, headers=headers)
        r = c.getresponse()
        text = r.read().decode()
        c.close()
        return r.status, text

    def test_wrong_key_says_what_to_copy(self):
        status, text = self.post({"x-ozen-key": "nope", "content-length": "4"})
        self.assertEqual(status, 403)
        self.assertIn("your key is wrong", text)
        self.assertIn("worker.json", text)

    def test_missing_content_length_is_411_not_a_dropped_connection(self):
        import socket
        with socket.create_connection(("127.0.0.1", self.port), timeout=5) as s:
            s.sendall(b"POST /decode HTTP/1.1\r\nHost: x\r\nx-ozen-key: k1\r\nConnection: close\r\n\r\n")
            reply = b""
            while chunk := s.recv(4096):
                reply += chunk
        self.assertTrue(reply.startswith(b"HTTP/1.0 411") or reply.startswith(b"HTTP/1.1 411"), reply[:80])
        self.assertIn(b"could not be sent", reply)

    def test_a_clip_that_is_not_whole_samples_is_400(self):
        status, text = self.post({"x-ozen-key": "k1", "content-length": "3"}, body=b"\0\0\0")
        self.assertEqual(status, 400)
        self.assertIn("incomplete", text)

    def test_a_non_ascii_key_is_refused_not_dropped(self):
        import socket
        with socket.create_connection(("127.0.0.1", self.port), timeout=5) as s:
            s.sendall("POST /decode HTTP/1.1\r\nHost: x\r\nx-ozen-key: ключ\r\ncontent-length: 4\r\nConnection: close\r\n\r\n".encode("utf-8") + b"\0\0\0\0")
            reply = b""
            while chunk := s.recv(4096):
                reply += chunk
        self.assertIn(b" 403 ", reply.split(b"\r\n")[0])
        self.assertIn(b"your key is wrong", reply)

    def test_an_empty_clip_is_400(self):
        status, text = self.post({"x-ozen-key": "k1", "content-length": "0"}, body=b"")
        self.assertEqual(status, 400)

    def test_a_failing_decode_is_500_and_the_server_keeps_running(self):
        with mock.patch.object(w, "decode", side_effect=RuntimeError("model gone")):
            status, text = self.post({"x-ozen-key": "k1", "content-length": "4"})
        self.assertEqual(status, 500)
        self.assertIn("decodes it instead", text)
        with mock.patch.object(w, "decode", return_value=None):
            self.assertEqual(self.post({"x-ozen-key": "k1", "content-length": "4"})[0], 422)

    def test_a_good_clip_returns_text_and_language(self):
        with mock.patch.object(w, "decode", return_value=("שלום", "he")):
            status, text = self.post({"x-ozen-key": "k1", "content-length": "4"})
        self.assertEqual(status, 200)
        self.assertEqual(w.json.loads(text), {"text": "שלום", "lang": "he"})


if __name__ == "__main__":
    unittest.main()
