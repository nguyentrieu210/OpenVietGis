"""Local socket framing tests. TLS certificate handshake needs separate fixture."""
import io
import socket
import threading
import time
import unittest
from mtls_transport import send,receive,HEADER
class FramingTests(unittest.TestCase):
    def test_roundtrip(self):
        a,b=socket.socketpair()
        with a,b:
            t=threading.Thread(target=send,args=(a,io.BytesIO(b"x"*70000),b"OVRQ",100000,time.monotonic()+5))
            t.start()
            out=io.BytesIO();receive(b,out,b"OVRQ",100000,time.monotonic()+5);t.join()
            self.assertEqual(out.read(),b"x"*70000)
    def test_reject_limit(self):
        a,b=socket.socketpair()
        with a,b:
            a.sendall(HEADER.pack(b"OVRQ",1001,b"0"*32))
            with self.assertRaises(ValueError):receive(b,io.BytesIO(),b"OVRQ",1000,time.monotonic()+5)
    def test_reject_digest(self):
        a,b=socket.socketpair()
        with a,b:
            a.sendall(HEADER.pack(b"OVRQ",3,b"0"*32)+b"abc")
            with self.assertRaises(ValueError):receive(b,io.BytesIO(),b"OVRQ",1000,time.monotonic()+5)
if __name__=="__main__":unittest.main()
