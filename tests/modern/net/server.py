#!/usr/bin/env python3
"""Local HTTP + TCP echo server for the P3.8 networking gate."""
import socket, threading, sys, time
def handle(c):
    try:
        data=b''
        while b'\r\n\r\n' not in data:
            d=c.recv(4096)
            if not d: return
            data+=d
        head,_,rest=data.partition(b'\r\n\r\n')
        lines=head.split(b'\r\n')
        method,path,_=lines[0].split(b' ',2)
        clen=0
        for l in lines[1:]:
            if l.lower().startswith(b'content-length:'): clen=int(l.split(b':',1)[1])
        body=rest
        while len(body)<clen:
            d=c.recv(4096)
            if not d: break
            body+=d
        if path==b'/chunked-upload':
            # read chunked request body and echo it
            hdr=data.split(b'\r\n\r\n',1)
            body=hdr[1] if len(hdr)>1 else b''
            while b'\r\n0\r\n\r\n' not in body:
                d=c.recv(4096)
                if not d: break
                body+=d
            txt=body.split(b'\r\n',1)[1].rsplit(b'\r\n0\r\n',1)[0] if b'\r\n' in body else b''
            out=b'chunked-echo:'+txt
            c.sendall(b'HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: '+str(len(out)).encode()+b'\r\nConnection: close\r\n\r\n'+out)
            return
        if path==b'/ws':
            # RFC 6455 WebSocket handshake + echo one text frame.
            import base64, hashlib
            key=b''
            for l in lines[1:]:
                if l.lower().startswith(b'sec-websocket-key:'): key=l.split(b':',1)[1].strip()
            acc=base64.b64encode(hashlib.sha1(key+b'258EAFA5-E914-47DA-95CA-C5AB0DC85B11').digest())
            c.sendall(b'HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: '+acc+b'\r\n\r\n')
            def rx(n):
                d=b''
                while len(d)<n:
                    x=c.recv(n-len(d))
                    if not x: return d
                    d+=x
                return d
            h=rx(2)
            op=h[0]&0x0f; ln=h[1]&0x7f; masked=h[1]&0x80
            if ln==126: ln=int.from_bytes(rx(2),'big')
            elif ln==127: ln=int.from_bytes(rx(8),'big')
            mk=rx(4) if masked else b''
            pl=rx(ln)
            if masked: pl=bytes(b^mk[i%4] for i,b in enumerate(pl))
            if op==8:
                c.sendall(bytes([0x88,2])+pl[:2]); return
            out=b'echo:'+pl
            c.sendall(bytes([0x81,len(out)])+out)
            h2=rx(2)
            if h2 and (h2[0]&0x0f)==8:
                ln2=h2[1]&0x7f
                mk2=rx(4) if h2[1]&0x80 else b''
                pl2=rx(ln2)
                if h2[1]&0x80: pl2=bytes(b^mk2[i%4] for i,b in enumerate(pl2))
                c.sendall(bytes([0x88,len(pl2)])+pl2)
            return
        if path==b'/hello':
            c.sendall(b'HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello')
        elif path==b'/echo':
            payload=b'echo:'+body
            c.sendall(b'HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: '+str(len(payload)).encode()+b'\r\nConnection: close\r\n\r\n'+payload)
        elif path==b'/chunked':
            c.sendall(b'HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n5\r\nchunk\r\n3\r\n-ok\r\n0\r\n\r\n')
        elif path==b'/redir':
            c.sendall(b'HTTP/1.1 302 Found\r\nLocation: /final\r\nContent-Length: 0\r\nConnection: close\r\n\r\n')
        elif path==b'/final':
            c.sendall(b'HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\nlanded!')
        else:
            c.sendall(b'HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n')
    except Exception:
        pass
    finally:
        c.close()
def http_loop(s):
    while True:
        try: c,_=s.accept()
        except Exception: return
        threading.Thread(target=handle,args=(c,),daemon=True).start()
def echo_loop(s):
    while True:
        try: c,_=s.accept()
        except Exception: return
        def h(c):
            try:
                d=c.recv(4096)
                if d: c.sendall(d)
            finally: c.close()
        threading.Thread(target=h,args=(c,),daemon=True).start()
http=socket.socket(); http.setsockopt(socket.SOL_SOCKET,socket.SO_REUSEADDR,1); http.bind(('127.0.0.1',18081)); http.listen(16)
echo=socket.socket(); echo.setsockopt(socket.SOL_SOCKET,socket.SO_REUSEADDR,1); echo.bind(('127.0.0.1',18082)); echo.listen(16)
threading.Thread(target=http_loop,args=(http,),daemon=True).start()
threading.Thread(target=echo_loop,args=(echo,),daemon=True).start()
# minimal HTTP proxy on 18083: answers absolute-URI requests directly
def proxy_handle(c, auth=False):
    try:
        data=b''
        while b'\r\n\r\n' not in data:
            d=c.recv(4096)
            if not d: return
            data+=d
        if auth:
            hdrs=data.split(b'\r\n\r\n',1)[0].lower()
            if b'proxy-authorization: basic dxnlcjpwyxnz' not in hdrs:
                c.sendall(b'HTTP/1.1 407 Proxy Authentication Required\r\nProxy-Authenticate: Basic realm="test"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n'); return
        line=data.split(b'\r\n',1)[0].decode('latin1')
        if line.startswith('CONNECT '):
            # HTTPS proxy tunnel: connect to the requested origin and relay bytes.
            import select
            host,port=line.split()[1].rsplit(':',1)
            up=socket.create_connection((host,int(port)),timeout=5)
            c.sendall(b'HTTP/1.1 200 Connection established\r\n\r\n')
            socks=[c,up]
            while True:
                r,_,_=select.select(socks,[],[],10)
                if not r: break
                for x in r:
                    y=up if x is c else c
                    d=x.recv(65536)
                    if not d: return
                    y.sendall(d)
        body=('proxied:'+line).encode()
        c.sendall(b'HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: '+str(len(body)).encode()+b'\r\nConnection: close\r\n\r\n'+body)
    except Exception: pass
    finally: c.close()
def proxy_loop(s, auth=False):
    while True:
        try: c,_=s.accept()
        except Exception: return
        threading.Thread(target=proxy_handle,args=(c,auth),daemon=True).start()
proxy=socket.socket(); proxy.setsockopt(socket.SOL_SOCKET,socket.SO_REUSEADDR,1); proxy.bind(('127.0.0.1',18083)); proxy.listen(16)
threading.Thread(target=proxy_loop,args=(proxy,),daemon=True).start()
# auth proxy on 18084: requires Proxy-Authorization: Basic user:pass
proxy2=socket.socket(); proxy2.setsockopt(socket.SOL_SOCKET,socket.SO_REUSEADDR,1); proxy2.bind(('127.0.0.1',18084)); proxy2.listen(16)
threading.Thread(target=proxy_loop,args=(proxy2,True),daemon=True).start()
time.sleep(120)
