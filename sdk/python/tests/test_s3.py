"""Files in a bucket of S3 as docs/blobs/s3-and-directories.md has them, through each way a store is reached.

The bytes in the bucket and the rows in the store, links a browser follows,
a server's client that names no bucket, and keys nothing prints. The bucket
is a double on this machine, at localhost/app/ and at app.localhost/, that
checks no signature, which the core's own tests do.
"""

from __future__ import annotations

import asyncio
import base64
import hashlib
import re
import threading
import urllib.request
from dataclasses import replace
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from typing import TYPE_CHECKING, Any
from urllib.parse import parse_qs, unquote, urlsplit

import pytest

import tinystore
from tinystore.blobs import FilesOptions

if TYPE_CHECKING:
    from collections.abc import Iterator

    from ways import Way

ACCESS = "AKOFTHETESTS"
SECRET = "a+secret/of-the-tests"


def shows(text: str) -> bool:
    """Whether a text shows a key: as it is, which an encoded open's repr has too, or in hex or base64."""
    for key in (ACCESS, SECRET):
        data = key.encode()
        # three places a key may start at in base64, its ends left out
        encoded = [base64.b64encode(bytes(at) + data).decode()[4:-4] for at in range(3)]
        if any(each in text for each in (key, data.hex(), *encoded)):
            return True
    return False


def etag(data: bytes) -> str:
    return f'"{hashlib.md5(data, usedforsecurity=False).hexdigest()}"'


class Bucket:
    """A bucket named app: its objects by key, and the service it answers at."""

    def __init__(self) -> None:
        self.objects: dict[str, bytes] = {}
        self.hosts: set[str] = set()
        """the hosts requests named, without their port"""
        bucket = self

        class Handler(BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, format: str, *args: Any) -> None:
                pass

            def do_PUT(self) -> None:
                source = self.headers.get("x-amz-copy-source")
                body = self.rfile.read(int(self.headers.get("content-length", "0")))
                if source is None:
                    bucket.objects[self.key()] = body
                    self.answer(200, b"", {"etag": etag(body)})
                    return
                found = bucket.objects.get(unquote(source).removeprefix("/app/"))
                if found is None:
                    self.missing()
                    return
                bucket.objects[self.key()] = found
                self.answer(200, f"<CopyObjectResult><ETag>{etag(found)}</ETag></CopyObjectResult>".encode())

            def do_GET(self) -> None:
                found = bucket.objects.get(self.key())
                if found is None:
                    self.missing()
                    return
                headers = {"etag": etag(found)}
                query = parse_qs(urlsplit(self.path).query)
                for name in ("content-type", "content-disposition"):
                    if asked := query.get(f"response-{name}"):
                        headers[name] = asked[0]
                part = re.fullmatch(r"bytes=(\d+)-", self.headers.get("range", ""))
                self.answer(206 if part else 200, found[int(part[1]) if part else 0 :], headers)

            do_HEAD = do_GET  # noqa: N815

            def do_DELETE(self) -> None:
                bucket.objects.pop(self.key(), None)
                self.send_response(204)
                self.end_headers()

            def key(self) -> str:
                host = self.headers["host"].split(":")[0]
                bucket.hosts.add(host)
                return unquote(urlsplit(self.path).path).removeprefix("/" if host == "app.localhost" else "/app/")

            def missing(self) -> None:
                self.answer(404, b"<Error><Code>NoSuchKey</Code></Error>")

            def answer(self, status: int, body: bytes, headers: dict[str, str] | None = None) -> None:
                self.send_response(status)
                for name, value in (headers or {}).items():
                    self.send_header(name, value)
                self.send_header("content-length", str(len(body)))
                self.end_headers()
                if self.command != "HEAD":
                    self.wfile.write(body)

        self._server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self._thread = threading.Thread(target=self._server.serve_forever, daemon=True)
        self._thread.start()

    def options(self, prefix: str = "prod/", endpoint: str | None = None) -> tinystore.S3:
        return tinystore.S3(
            endpoint=endpoint or f"http://127.0.0.1:{self._server.server_address[1]}",
            bucket="app",
            prefix=prefix,
            access_key=ACCESS,
            secret_key=SECRET,
            keep="1h",
        )

    def hosted(self) -> tinystore.S3:
        """The same bucket, which requests name in the host."""
        endpoint = f"http://localhost:{self._server.server_address[1]}"
        return replace(self.options(endpoint=endpoint), addressing="virtual")

    def kept(self, name: str) -> list[bytes]:
        """The bytes of a set's objects, but the one that names the prefix's owner."""
        kept = [(key, data) for key, data in list(self.objects.items()) if key.startswith(f"prod/{name}/")]
        return [data for key, data in kept if not key.endswith("-owner")]

    def stop(self) -> None:
        self._server.shutdown()
        self._server.server_close()
        self._thread.join()


@pytest.fixture
def bucket() -> Iterator[Bucket]:
    started = Bucket()
    yield started
    started.stop()


@pytest.fixture
def named(way: Way, bucket: Bucket) -> Bucket:
    """The bucket, for a client that names one itself."""
    if way.token:
        pytest.skip("a connection that came with a token names no bucket")
    return bucket


async def browser(url: str, body: bytes | None = None) -> tuple[int, dict[str, str], bytes]:
    """What a browser does with an address: fetches it, or puts a body to it."""
    # as a browser finds every name under localhost, which not every system's resolver does
    host = urlsplit(url).netloc
    here = url.replace("//app.localhost:", "//127.0.0.1:")

    def fetched() -> tuple[int, dict[str, str], bytes]:
        request = urllib.request.Request(
            here, data=body, method="GET" if body is None else "PUT", headers={"host": host}
        )
        with urllib.request.urlopen(request, timeout=10) as answer:
            return answer.status, {name.lower(): value for name, value in answer.headers.items()}, answer.read()

    return await asyncio.to_thread(fetched)


# contract: SEC-09
async def test_a_connection_that_came_with_a_token_names_no_bucket(
    way: Way, bucket: Bucket, store: tinystore.Store
) -> None:
    if not way.token:
        pytest.skip("a client of this machine names a bucket of its own")
    with pytest.raises(tinystore.InvalidError) as refused:
        await store.files("spaces", s3=bucket.options()).head("a")
    assert not shows(repr(refused.value) + str(refused.value))
    assert bucket.objects == {}


# contract: BLOB-31
async def test_the_bytes_lie_in_the_bucket_and_come_back_whole_or_by_a_range(
    named: Bucket, store: tinystore.Store
) -> None:
    files = store.files("spaces", s3=named.options())
    large = bytes((i * 31) & 0xFF for i in range(100 << 10))
    await files.put("42/a.txt", "small", content_type="text/plain")
    await files.put("42/b.bin", large)
    assert named.kept("spaces") == [b"small", large]
    small = await files.get("42/a.txt")
    assert small is not None and await small.text() == "small"
    file = await files.get("42/b.bin")
    assert file is not None and await file.read() == large
    assert await file.slice(90_000, 90_100).read() == large[90_000:90_100]
    assert (await files.folder(42).usage()).size == 5 + len(large)

    with pytest.raises(tinystore.ConflictError) as refused:
        await store.files("spaces", s3=named.options(prefix="other/")).head("42/a.txt")
    assert not shows(repr(refused.value) + str(refused.value))


async def test_a_link_reads_a_file_from_the_bucket_shown_or_saved_under_a_name(
    named: Bucket, store: tinystore.Store
) -> None:
    files = store.files("linked", s3=named.options())
    await files.put("42/report.txt", "the report", content_type="text/plain")
    url = await files.folder(42).link("report.txt", ttl="5m")
    assert url is not None
    _, headers, body = await browser(url)
    assert (headers["content-type"], body) == ("text/plain", b"the report")
    url = await files.link("42/report.txt", ttl="5m", download="Report.txt")
    assert url is not None
    _, headers, body = await browser(url)
    assert 'filename="Report.txt"' in headers["content-disposition"] and body == b"the report"
    assert await files.link("42/none.txt", ttl="5m") is None

    here = store.files("on-this-disk")
    await here.put("a", "a")
    with pytest.raises(tinystore.InvalidError):
        await here.link("a", ttl="5m")


# contract: BLOB-35
async def test_a_bucket_in_the_host_takes_its_requests_and_its_links_there(
    named: Bucket, store: tinystore.Store
) -> None:
    hosted = named.hosted()
    files = store.files("hosted", s3=hosted)
    await files.put("42/report.txt", "the report")
    url = await files.link("42/report.txt", ttl="5m")
    assert url is not None
    assert url.startswith(hosted.endpoint.replace("//", "//app.") + "/prod/hosted/")
    assert (await browser(url))[2] == b"the report"
    slot = await files.reserve("film.mp4", size=4, hold="1h")
    assert (await browser(await slot.link(), b"film"))[0] == 200
    await slot.commit()
    film = await files.get("film.mp4")
    assert film is not None and await film.read() == b"film"
    assert named.hosts == {"app.localhost"}

    by_path = store.files("hosted", s3=replace(hosted, addressing="path"))
    url = await by_path.link("film.mp4", ttl="5m")
    assert url is not None and "/app/prod/hosted/" in url

    with pytest.raises(tinystore.InvalidError) as refused:
        await store.files("nowhere", s3=replace(named.options(), addressing="virtual")).head("a")
    assert refused.value.reason == "blobs/bucket-host"


# contract: BLOB-31, BLOB-33
async def test_a_browser_sends_a_slot_its_bytes_which_its_check_lands_for_the_commit(
    named: Bucket, store: tinystore.Store
) -> None:
    app = await store.database("app")
    files = app.files("films", s3=named.options())
    film = bytes([7]) * (100 << 10)
    slot = await files.reserve("film.mp4", size=len(film), hold="1h", content_type="video/mp4")
    url = await slot.link()
    assert not await slot.check()
    with pytest.raises(tinystore.InvalidError):
        await slot.commit()
    assert (await browser(url, film))[0] == 200
    assert await slot.check()
    assert await slot.check()
    assert await files.head("film.mp4") is None

    async def publish(tx: tinystore.SqlTx) -> tinystore.FileInfo:
        return await tx.with_(slot).commit()

    info = await app.tx(publish)
    assert (info.size, info.content_type) == (len(film), "video/mp4")

    # the link still works, and what it writes now is no file's
    assert (await browser(url, bytes([8]) * len(film)))[0] == 200
    file = await files.get("film.mp4")
    assert file is not None and file.etag == info.etag
    assert await file.read() == film


# contract: SEC-09
async def test_no_repr_and_no_error_shows_the_keys(named: Bucket, store: tinystore.Store) -> None:
    options = named.options()
    assert not shows(repr(options) + str(options) + repr(FilesOptions(s3=options)))
    app = await store.database("app")
    for files in (store.files("hidden", s3=options), app.files("hidden", s3=options)):
        slot = await files.reserve("a", size=1, hold="1h")
        printed = [files, vars(files), slot, vars(slot), vars(slot)["_parts"], store, app]
        assert [each for each in printed if shows(repr(each))] == []
    with pytest.raises(tinystore.InvalidError) as refused:
        await store.files("wrong", s3=named.options(endpoint="ftp://nowhere/at/all")).put("a", "a")
    assert not shows(repr(refused.value) + str(refused.value))
