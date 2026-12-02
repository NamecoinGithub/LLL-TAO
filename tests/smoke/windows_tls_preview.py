import http.client
from pathlib import Path
import socket
import ssl
import subprocess
import sys
import tempfile
import time
import warnings


HOST = "127.0.0.1"


def main(binary):
    with socket.socket() as reserve:
        reserve.bind((HOST, 0))
        api_port = reserve.getsockname()[1]
    with tempfile.TemporaryDirectory(prefix="nexus-windows-tls-") as name:
        data = Path(name)
        (data / "unsupported").mkdir()
        (data / "legacy").mkdir()
        settings = [
            binary, "-testnet=1", "-regtest=1", "-nodns=1", "-seedconnect=0", "-lookup=0",
            "-manager=0", "-listen=0", "-apiauth=0", "-apissl=1", "-apisslrequired=1",
            "-apithreads=1", f"-apisslport={api_port}", "-threads=1", "-verbose=3",
        ]
        result = subprocess.run(
            [*settings, f"-datadir={data / 'unsupported'}", "-p2ptls=1"],
            cwd=Path(binary).parent, capture_output=True, timeout=60, text=True, errors="replace",
        )
        assert result.returncode == 1, (result.returncode, result.stdout[-3000:], result.stderr)
        assert "P2P TLS pilot requires POSIX identity storage" in result.stdout, result.stdout[-3000:]
        assert "Started up in" not in result.stdout
        print("Windows refused unsupported P2P TLS without reporting readiness")

        log = data / "console.log"
        with log.open("wb") as file:
            process = subprocess.Popen(
                [*settings, f"-datadir={data / 'legacy'}"],
                cwd=Path(binary).parent, stdout=file, stderr=subprocess.STDOUT,
            )
            try:
                until = time.monotonic() + 60
                while "Started up in" not in log.read_text(errors="replace"):
                    assert process.poll() is None and time.monotonic() < until, log.read_text(errors="replace")[-3000:]
                    time.sleep(0.25)
                for version in (ssl.TLSVersion.TLSv1, ssl.TLSVersion.TLSv1_1,
                                ssl.TLSVersion.TLSv1_2, ssl.TLSVersion.TLSv1_3):
                    context = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
                    context.check_hostname = False
                    context.verify_mode = ssl.CERT_NONE
                    context.set_ciphers("DEFAULT:@SECLEVEL=0")
                    with warnings.catch_warnings():
                        warnings.simplefilter("ignore", DeprecationWarning)
                        context.minimum_version = context.maximum_version = version
                    connection = http.client.HTTPSConnection(HOST, api_port, context=context, timeout=5)
                    try:
                        connection.connect()
                        assert version >= ssl.TLSVersion.TLSv1_2, version
                        connection.request("GET", "/system/get/info")
                        with connection.getresponse() as response:
                            assert response.status == 200 and response.read(), response.status
                        print(f"Windows Core API HTTP request worked over {version.name}")
                    except ssl.SSLError as error:
                        assert version < ssl.TLSVersion.TLSv1_2
                        assert error.reason == "TLSV1_ALERT_PROTOCOL_VERSION", error
                        print(f"Windows Core rejected {version.name}")
                    finally:
                        connection.close()
            finally:
                if process.poll() is None:
                    process.terminate()
                    process.wait(timeout=15)


if __name__ == "__main__":
    main(str(Path(sys.argv[1]).resolve(strict=True)))
