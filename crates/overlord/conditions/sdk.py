# Overlord condition SDK (Python), prepended to every python3 condition script. It reaches overlordd through its public
# API only, GET, with the read-scoped token in OVERLORD_TOKEN. `ovl_get("ticket-states/my-slug")` returns the decoded
# JSON body; a 404 (the named thing does not exist) ends the script with 3, any other failure with 2, both saying why.
# `ovl_arg("pr")` reads the card's argument `pr` (COND_PR); `ovl_since()` is when the card was raised (epoch seconds).
import json as _ovl_json
import os as _ovl_os
import sys as _ovl_sys
import urllib.error as _ovl_error
import urllib.parse as _ovl_parse
import urllib.request as _ovl_request


def ovl_arg(param):
    name = "COND_" + param.upper().replace("-", "_")
    value = _ovl_os.environ.get(name, "")
    if not value:
        print(f"{param} is required", file=_ovl_sys.stderr)
        _ovl_sys.exit(2)
    return value


def ovl_since():
    return float(_ovl_os.environ.get("OVERLORD_SINCE", "0"))


def ovl_seg(text):
    return _ovl_parse.quote(text, safe="")


def ovl_get(path, **query):
    query = {"project": _ovl_os.environ["OVERLORD_KEY"], **query}
    url = f"{_ovl_os.environ['OVERLORD_URL']}/api/{path}?{_ovl_parse.urlencode(query)}"
    request = _ovl_request.Request(
        url, headers={"authorization": f"Bearer {_ovl_os.environ['OVERLORD_TOKEN']}"}
    )
    try:
        with _ovl_request.urlopen(request, timeout=30) as answer:
            return _ovl_json.loads(answer.read())
    except _ovl_error.HTTPError as e:
        body = e.read().decode("utf-8", "replace")
        if e.code == 404:
            try:
                why = _ovl_json.loads(body).get("error") or f"not found: {path}"
            except ValueError:
                why = f"not found: {path}"
            print(why, file=_ovl_sys.stderr)
            _ovl_sys.exit(3)
        print(f"overlordd answered {e.code} for {path}: {body[:300]}", file=_ovl_sys.stderr)
        _ovl_sys.exit(2)
    except (_ovl_error.URLError, OSError) as e:
        print(f"cannot reach overlordd at {_ovl_os.environ['OVERLORD_URL']}: {e}", file=_ovl_sys.stderr)
        _ovl_sys.exit(2)


def ovl_fetch(url, method="GET", headers=None, body=None, secret=None):
    """A lens's refresh script calls an external HTTPS API through overlordd's egress proxy: `secret` names a secret by
    reference, `{"ref": "secret:perso/NAME", "header": "Authorization", "prefix": "Bearer "}` or `{"ref": ..., "query":
    "appid"}`, and overlordd adds its value once the user allowed this lens to send it to that host. Returns
    `{"status", "headers", "body"}` (the body as text); a refusal (no consent yet, a revoked host) ends the script with
    2, saying why."""
    request = {"url": url, "method": method}
    if headers:
        request["headers"] = headers
    if body is not None:
        request["body"] = body
    if secret:
        request["secret"] = secret
    lens = _ovl_os.environ.get("OVERLORD_LENS", "")
    if not lens:
        print("ovl_fetch runs in a lens's refresh script only", file=_ovl_sys.stderr)
        _ovl_sys.exit(2)
    query = _ovl_parse.urlencode({"project": _ovl_os.environ["OVERLORD_KEY"]})
    target = f"{_ovl_os.environ['OVERLORD_URL']}/api/lenses/{ovl_seg(lens)}/fetch?{query}"
    sent = _ovl_request.Request(
        target,
        data=_ovl_json.dumps(request).encode(),
        method="POST",
        headers={
            "authorization": f"Bearer {_ovl_os.environ['OVERLORD_TOKEN']}",
            "content-type": "application/json",
        },
    )
    try:
        with _ovl_request.urlopen(sent, timeout=45) as answer:
            return _ovl_json.loads(answer.read())
    except _ovl_error.HTTPError as e:
        text = e.read().decode("utf-8", "replace")
        try:
            why = _ovl_json.loads(text).get("error") or text[:300]
        except ValueError:
            why = text[:300]
        print(f"fetch {url}: {why}", file=_ovl_sys.stderr)
        _ovl_sys.exit(2)
    except (_ovl_error.URLError, OSError) as e:
        print(f"cannot reach overlordd at {_ovl_os.environ['OVERLORD_URL']}: {e}", file=_ovl_sys.stderr)
        _ovl_sys.exit(2)
