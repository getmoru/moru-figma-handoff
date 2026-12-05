from __future__ import annotations

import datetime as dt
import email.utils
import ipaddress
import json
import os
import socket
import subprocess
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path
from typing import Any

from figma_native_probe import standalone_binary


API_BASE_URL = "https://api.figma.com/v1"
USER_AGENT = "moru-core-figma-handoff/1.0"
_API_ORIGIN = "https://api.figma.com"
_MAX_API_BYTES = 16 * 1024 * 1024
_MAX_DOWNLOAD_BYTES = 64 * 1024 * 1024
_MAX_RETRY_DELAY_SECONDS = 8.0
_RETRYABLE_STATUS = {429, 500, 502, 503, 504}
_LOCAL_HOST_SUFFIXES = (".localhost", ".local", ".internal")


class FigmaApi:
    """Authenticated Figma JSON access and isolated unsigned asset downloads."""

    def __init__(
        self,
        token: str,
        timeout: int,
        retries: int = 2,
        max_download_bytes: int = _MAX_DOWNLOAD_BYTES,
    ) -> None:
        if timeout <= 0:
            raise ValueError("timeout must be greater than zero")
        if retries < 0:
            raise ValueError("retries must not be negative")
        if max_download_bytes <= 0:
            raise ValueError("max_download_bytes must be greater than zero")
        self._token = token
        self._timeout = timeout
        self._retries = retries
        self._max_download_bytes = max_download_bytes
        self._native = None
        if (os.environ.get("MORU_FIGMA_USE_RUST_HTTP") == "1"
                and os.environ.get("MORU_LAUNCHER_BACKEND") != "python"):
            self._native = standalone_binary(Path(__file__).resolve().parents[2])

    def get_json(self, url: str) -> dict[str, Any]:
        if self._native is not None:
            receipt = _request_native(self, "api", url, {"token": self._token})
            result = receipt.get("data")
            if isinstance(result, dict):
                return result
            raise RuntimeError("Figma API returned a non-object JSON response.")
        _validate_api_url(url)
        request = urllib.request.Request(
            url,
            headers={"X-Figma-Token": self._token, "User-Agent": USER_AGENT},
        )
        opener = urllib.request.build_opener(_SameOriginRedirectHandler())
        for attempt in range(self._retries + 1):
            try:
                with opener.open(request, timeout=self._timeout) as response:
                    payload = _read_limited(response, _MAX_API_BYTES)
                parsed = json.loads(payload.decode("utf-8"))
                if not isinstance(parsed, dict):
                    raise RuntimeError("Figma API returned a non-object JSON response.")
                return parsed
            except urllib.error.HTTPError as error:
                if error.code in _RETRYABLE_STATUS and attempt < self._retries:
                    time.sleep(_retry_delay_seconds(_header(error.headers, "Retry-After"), attempt))
                    continue
                raise RuntimeError(f"Figma API failed ({error.code}).") from error
            except urllib.error.URLError as error:
                if attempt < self._retries:
                    time.sleep(_retry_delay_seconds(None, attempt))
                    continue
                raise RuntimeError("Figma API request failed (network error).") from error
            except (UnicodeDecodeError, json.JSONDecodeError) as error:
                raise RuntimeError("Figma API returned invalid JSON.") from error

        raise AssertionError("unreachable")

    def download(self, url: str, output_path: Path, expected_format: str | None = None) -> None:
        image_format = (expected_format or output_path.suffix.lstrip(".")).lower()
        if image_format == "jpeg":
            image_format = "jpg"
        if self._native is not None:
            receipt = _request_native(self, "asset", url, {
                "output": str(output_path), "format": image_format, "maxBytes": self._max_download_bytes,
            })
            if receipt.get("downloaded") is True:
                return
            raise RuntimeError("Figma asset download failed (invalid native response).")
        _validate_public_https_url(url)
        if image_format not in {"png", "jpg", "svg", "pdf"}:
            raise RuntimeError("Unsupported rendered asset format.")

        request = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
        opener = urllib.request.build_opener(_PublicHttpsRedirectHandler())
        for attempt in range(self._retries + 1):
            try:
                with opener.open(request, timeout=self._timeout) as response:
                    _validate_content_length(response, self._max_download_bytes)
                    _validate_content_type(response, image_format)
                    _stream_validated_file(
                        response,
                        output_path,
                        image_format,
                        self._max_download_bytes,
                    )
                return
            except urllib.error.HTTPError as error:
                if error.code in _RETRYABLE_STATUS and attempt < self._retries:
                    time.sleep(_retry_delay_seconds(_header(error.headers, "Retry-After"), attempt))
                    continue
                raise RuntimeError(f"Figma asset download failed ({error.code}).") from error
            except urllib.error.URLError as error:
                if attempt < self._retries:
                    time.sleep(_retry_delay_seconds(None, attempt))
                    continue
                raise RuntimeError("Figma asset download failed (network error).") from error
            except OSError as error:
                raise RuntimeError("Figma asset download failed (filesystem error).") from error

    def native_flow(self, file_key: str, start: str, depth: int) -> dict[str, Any] | None:
        if self._native is None:
            return None
        receipt = _request_native(self, "flow", "", {
            "fileKey": file_key, "startNodeId": start, "maxFlowDepth": depth, "token": self._token,
        })
        flow = receipt.get("flow")
        if (not isinstance(flow, dict)
                or not all(type(flow.get(key)) is list for key in ("raw", "edges", "warnings"))
                or not all(type(flow.get(key)) is dict for key in ("documents", "styles", "componentIndex"))):
            raise RuntimeError("Figma API failed (invalid native flow response).")
        return flow


def native_render_batches(api: FigmaApi, urls: list[str]) -> list[dict[str, Any]] | None:
    if api._native is None or not 1 <= len(urls) <= 16 or sum(map(len, urls)) > 128 * 1024:
        return None
    receipt = _request_native(api, "render-batches", "", {"urls": urls, "token": api._token})
    batches = receipt.get("batches")
    if (type(batches) is not list or len(batches) != len(urls)
            or any(type(batch) is not dict or not (
                set(batch) == {"images"} and type(batch["images"]) is dict
                or set(batch) == {"error"} and type(batch["error"]) is str
                or set(batch) == {"malformed"} and batch["malformed"] is True
            ) for batch in batches)):
        raise RuntimeError("Figma API failed (invalid native render response).")
    return batches


def native_metadata(
    api: FigmaApi, file_key: str, documents: dict[str, Any], include_fills: bool,
) -> dict[str, Any] | None:
    if type(api) is not FigmaApi or api._native is None:
        return None
    known = list(documents)
    if len(known) > 16000 or sum(map(len, known)) > 65536:
        return None
    receipt = _request_native(api, "metadata", "", {
        "fileKey": file_key, "knownNodeIds": known, "includeImageFills": include_fills, "token": api._token,
    }).get("metadata")
    if (type(receipt) is not dict
            or "fills" not in receipt
            or any(type(receipt.get(key)) is not dict for key in ("styles", "variables", "styleDetails"))
            or (receipt.get("fills") is not None and type(receipt["fills"]) is not dict)
            or any(type(receipt.get(key)) is not list or any(type(row) is not str for row in receipt[key])
                   for key in ("knownStyleNodeIds", "warnings"))
            or any(node not in documents for node in receipt["knownStyleNodeIds"])):
        raise RuntimeError("Figma API failed (invalid native metadata response).")
    return receipt


def _request_native(self, mode: str, url: str, fields: dict[str, Any]) -> dict[str, Any]:
    request = {"mode": mode, "url": url, "timeout": self._timeout, "retries": self._retries, **fields}
    prefix = "Figma asset download" if mode == "asset" else "Figma API"
    timeout = None if mode in {"flow", "metadata"} else (self._timeout * 6 + 8) * (self._retries + 1) + 5
    if mode == "render-batches":
        timeout *= (len(fields["urls"]) + 3) // 4
    try:
        completed = subprocess.run(
            [str(self._native), "--figma-request"], input=json.dumps(request).encode("utf-8"),
            capture_output=True, env={}, timeout=timeout,
        )
        receipt = json.loads(completed.stdout) if completed.returncode == 0 else None
    except (OSError, subprocess.TimeoutExpired, ValueError, RecursionError):
        receipt = None
    if not isinstance(receipt, dict):
        raise RuntimeError(f"{prefix} failed (invalid native response).")
    if type(receipt.get("status")) is int:
        raise RuntimeError(f"{prefix} failed ({receipt['status']}).")
    if isinstance(receipt.get("error"), str):
        raise RuntimeError(receipt["error"])
    return receipt


class _SameOriginRedirectHandler(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req: Any, fp: Any, code: int, msg: str, headers: Any, newurl: str) -> Any:
        _validate_api_url(newurl)
        return super().redirect_request(req, fp, code, msg, headers, newurl)


class _PublicHttpsRedirectHandler(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req: Any, fp: Any, code: int, msg: str, headers: Any, newurl: str) -> Any:
        _validate_public_https_url(newurl)
        redirected = super().redirect_request(req, fp, code, msg, headers, newurl)
        if redirected is not None:
            redirected.remove_header("X-Figma-Token")
        return redirected


def _validate_api_url(url: str) -> None:
    parsed = urllib.parse.urlsplit(url)
    if parsed.scheme.lower() != "https" or _origin(parsed) != _API_ORIGIN:
        raise RuntimeError("Figma API URL must use the trusted HTTPS origin.")


def _validate_public_https_url(url: str) -> None:
    parsed = urllib.parse.urlsplit(url)
    host = (parsed.hostname or "").lower().rstrip(".")
    if parsed.scheme.lower() != "https" or not host or parsed.username or parsed.password:
        raise RuntimeError("Figma asset URL must be public HTTPS.")
    if host == "localhost" or host.endswith(_LOCAL_HOST_SUFFIXES):
        raise RuntimeError("Figma asset URL must not target a local host.")
    try:
        address = ipaddress.ip_address(host.strip("[]"))
    except ValueError:
        try:
            addresses = {
                ipaddress.ip_address(sockaddr[0])
                for _, _, _, _, sockaddr in socket.getaddrinfo(
                    host, parsed.port or 443, type=socket.SOCK_STREAM
                )
            }
        except (OSError, ValueError) as error:
            raise RuntimeError("Figma asset host could not be resolved safely.") from error
        if not addresses or any(not candidate.is_global for candidate in addresses):
            raise RuntimeError("Figma asset URL must not target a private address.")
        return
    if not address.is_global:
        raise RuntimeError("Figma asset URL must not target a private address.")


def _origin(parsed: urllib.parse.SplitResult) -> str:
    host = (parsed.hostname or "").lower().rstrip(".")
    port = parsed.port
    if port in (None, 443):
        return f"https://{host}"
    return f"https://{host}:{port}"


def _retry_delay_seconds(retry_after: str | None, attempt: int) -> float:
    fallback = min(1.5 * (attempt + 1), _MAX_RETRY_DELAY_SECONDS)
    delay = fallback
    if retry_after:
        try:
            delay = max(float(retry_after), fallback)
        except ValueError:
            try:
                retry_at = email.utils.parsedate_to_datetime(retry_after)
            except (TypeError, ValueError, IndexError, OverflowError):
                retry_at = None
            if retry_at is not None:
                if retry_at.tzinfo is None:
                    retry_at = retry_at.replace(tzinfo=dt.timezone.utc)
                delay = max(
                    (retry_at - dt.datetime.now(dt.timezone.utc)).total_seconds(),
                    fallback,
                )
    return max(0.0, min(delay, _MAX_RETRY_DELAY_SECONDS))


def _read_limited(response: Any, limit: int) -> bytes:
    payload = response.read(limit + 1)
    if len(payload) > limit:
        raise RuntimeError("Figma response exceeded the configured size limit.")
    return payload


def _header(headers: Any, name: str) -> str | None:
    if headers is None:
        return None
    value = headers.get(name)
    return str(value) if value is not None else None


def _validate_content_length(response: Any, limit: int) -> None:
    value = _header(getattr(response, "headers", None), "Content-Length")
    if value is None:
        return
    try:
        length = int(value)
    except ValueError as error:
        raise RuntimeError("Figma asset returned an invalid Content-Length.") from error
    if length < 0 or length > limit:
        raise RuntimeError("Figma asset exceeded the configured size limit.")


def _validate_content_type(response: Any, image_format: str) -> None:
    value = _header(getattr(response, "headers", None), "Content-Type")
    if not value:
        return
    media_type = value.split(";", 1)[0].strip().lower()
    allowed = {
        "png": {"image/png", "application/octet-stream"},
        "jpg": {"image/jpeg", "application/octet-stream"},
        "svg": {"image/svg+xml", "text/xml", "application/xml", "application/octet-stream"},
        "pdf": {"application/pdf", "application/octet-stream"},
    }[image_format]
    if media_type not in allowed:
        raise RuntimeError("Figma asset returned an unexpected content type.")


def _stream_validated_file(response: Any, output_path: Path, image_format: str, limit: int) -> None:
    output_path.parent.mkdir(parents=True, exist_ok=True)
    temporary = output_path.with_name(f".{output_path.name}.{os.getpid()}.part")
    total = 0
    prefix = bytearray()
    try:
        with temporary.open("wb") as handle:
            while True:
                chunk = response.read(min(64 * 1024, limit - total + 1))
                if not chunk:
                    break
                total += len(chunk)
                if total > limit:
                    raise RuntimeError("Figma asset exceeded the configured size limit.")
                if len(prefix) < 512:
                    prefix.extend(chunk[: 512 - len(prefix)])
                handle.write(chunk)
        if total == 0 or not _matches_signature(bytes(prefix), image_format):
            raise RuntimeError("Figma asset content did not match the requested format.")
        temporary.replace(output_path)
    finally:
        if temporary.exists():
            temporary.unlink()


def _matches_signature(prefix: bytes, image_format: str) -> bool:
    if image_format == "png":
        return prefix.startswith(b"\x89PNG\r\n\x1a\n")
    if image_format == "jpg":
        return prefix.startswith(b"\xff\xd8\xff")
    if image_format == "pdf":
        return prefix.startswith(b"%PDF-")
    text = prefix.lstrip(b"\xef\xbb\xbf\x00\t\r\n ").lower()
    return text.startswith(b"<svg") or (text.startswith(b"<?xml") and b"<svg" in text)
