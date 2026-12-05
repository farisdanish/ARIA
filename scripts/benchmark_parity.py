#!/usr/bin/env python3
"""Reproducible seeded HTTP write/read benchmark for ARIA Rust vs Flask."""
from __future__ import annotations

import argparse
import json
import statistics
import time
import urllib.request
from concurrent.futures import ThreadPoolExecutor


def _request(url: str, method: str = "GET", headers: dict | None = None, body: dict | None = None) -> tuple[int, float]:
    data = json.dumps(body).encode("utf-8") if body is not None else None
    req_headers = {"Content-Type": "application/json", **(headers or {})}
    req = urllib.request.Request(url, data=data, headers=req_headers, method=method)
    t0 = time.perf_counter()
    try:
        with urllib.request.urlopen(req, timeout=10) as resp:
            resp.read()
            return resp.status, (time.perf_counter() - t0) * 1000.0
    except urllib.error.HTTPError as err:
        return err.code, (time.perf_counter() - t0) * 1000.0


def run_benchmark(base_url: str, device_token: str, room_id: int, total: int, concurrency: int) -> dict:
    headers = {"Authorization": f"Bearer {device_token}"}
    latencies: list[float] = []
    ok_count = 0
    statuses: dict[int, int] = {}

    def _one(i: int) -> tuple[int, float]:
        return _request(
            f"{base_url.rstrip('/')}/api/accesslogs",
            method="POST",
            headers={**headers, "Idempotency-Key": f"bench-{int(time.time())}-{i}"},
            body={"RoomID": room_id, "Status": 1},
        )

    t_start = time.perf_counter()
    with ThreadPoolExecutor(max_workers=concurrency) as pool:
        for status, ms in pool.map(_one, range(total)):
            statuses[status] = statuses.get(status, 0) + 1
            latencies.append(ms)
            if status in (200, 201):
                ok_count += 1
    elapsed = max(time.perf_counter() - t_start, 1e-6)
    latencies.sort()
    p50 = statistics.median(latencies) if latencies else 0.0
    p95 = latencies[int(0.95 * len(latencies))] if latencies else 0.0
    return {
        "base_url": base_url,
        "total": total,
        "concurrency": concurrency,
        "ok_count": ok_count,
        "rps_ok": round(ok_count / elapsed, 2),
        "p50_ms": round(p50, 2),
        "p95_ms": round(p95, 2),
        "statuses": statuses,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description="ARIA seeded POST /api/accesslogs benchmark")
    parser.add_argument("--base-url", default="http://127.0.0.1:8001")
    parser.add_argument("--device-token", required=True)
    parser.add_argument("--room-id", type=int, default=1)
    parser.add_argument("--total", type=int, default=100)
    parser.add_argument("--concurrency", type=int, default=10)
    args = parser.parse_args()
    result = run_benchmark(args.base_url, args.device_token, args.room_id, args.total, args.concurrency)
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
