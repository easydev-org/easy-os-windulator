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
time.sleep(120)
