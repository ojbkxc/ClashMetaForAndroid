"""Local untrusted TLS test: actual Rust client must reject before HTTP.
Pass the exact desktop cargo test executable built with --no-default-features.
Requires Python+OpenSSL; does not reach any remote IP or real account.
"""
from pathlib import Path
import os
import socket
import ssl
import subprocess
import sys
import tempfile
import threading

def main():
    binary = Path(sys.argv[1]).resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="v2board-tls-fixture-") as tmp:
        root = Path(tmp)
        key, cert = root/"key.pem", root/"cert.pem"
        subprocess.run(["openssl","req","-x509","-newkey","rsa:2048","-nodes",
                        "-subj","/CN=127.0.0.1","-addext","subjectAltName=IP:127.0.0.1",
                        "-days","1","-keyout",str(key),"-out",str(cert)],
                       check=True,capture_output=True)
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.load_cert_chain(cert,key)
        evidence = []
        with socket.socket() as listener:
            listener.bind(("127.0.0.1",0))
            listener.listen(1)
            listener.settimeout(8)
            origin = f"https://127.0.0.1:{listener.getsockname()[1]}"
            def server():
                try:
                    conn,_ = listener.accept()
                    with conn:
                        conn.settimeout(5)
                        try:
                            with context.wrap_socket(conn,server_side=True) as tls:
                                evidence.append(("unexpectedly-trusted",len(tls.recv(4096))))
                        except ssl.SSLError:
                            evidence.append(("tls-rejected",0))
                except Exception:
                    evidence.append(("fixture-error",0))
            thread=threading.Thread(target=server)
            thread.start()
            env=dict(os.environ,LXSEEK_V2BOARD_TLS_FIXTURE=origin)
            result=subprocess.run([str(binary),"--exact","v2board::tests::v2board_untrusted_tls_never_persists_account","--ignored","--nocapture"],
                                  env=env,capture_output=True,text=True,timeout=10)
            thread.join(9)
            assert result.returncode==0 and "1 passed" in result.stdout, result.stdout+result.stderr
            assert evidence==[("tls-rejected",0)],evidence
    print("actual local TLS handshake rejected; zero HTTP bytes accepted; no session persisted")
if __name__=="__main__":
    main()
