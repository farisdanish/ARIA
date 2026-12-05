"""Contract tests for the isolated Python ML face recognition service."""
from __future__ import annotations

import base64
import importlib.util
from pathlib import Path

SERVICE_APP_PATH = Path(__file__).resolve().parents[1] / "app.py"
_SPEC = importlib.util.spec_from_file_location("face_recognition_app", SERVICE_APP_PATH)
assert _SPEC is not None and _SPEC.loader is not None
_MODULE = importlib.util.module_from_spec(_SPEC)
_SPEC.loader.exec_module(_MODULE)
FaceRecognitionEngine = _MODULE.FaceRecognitionEngine
create_ml_app = _MODULE.create_ml_app


class StubEngine(FaceRecognitionEngine):
    def __init__(self) -> None:
        super().__init__("unused.npz", "unused-embeds.npz")

    def recognize_image_bytes(self, image_bytes: bytes) -> dict:
        return {
            "status": "success",
            "identity": "stud1",
            "confidence": 0.94,
            "access": "granted",
        }

    def embed_image_bytes(self, image_bytes: bytes) -> list[float]:
        return [0.1] * 512


def test_health_live_returns_ok():
    client = create_ml_app(StubEngine()).test_client()
    resp = client.get("/health/live")
    assert resp.status_code == 200
    assert resp.get_json() == {"status": "ok"}


def test_recognize_returns_structured_match():
    client = create_ml_app(StubEngine()).test_client()
    b64 = base64.b64encode(b"fake-jpeg-bytes").decode("ascii")
    resp = client.post("/ml/recognize", json={"image": f"data:image/jpeg;base64,{b64}"})
    assert resp.status_code == 200
    body = resp.get_json()
    assert body["status"] == "success"
    assert body["identity"] == "stud1"
    assert body["access"] == "granted"


def test_recognize_rejects_invalid_payload():
    client = create_ml_app(StubEngine()).test_client()
    resp = client.post("/ml/recognize", json={"image": "!!!not-base64!!!"})
    assert resp.status_code == 400


def test_embed_returns_512_vector():
    client = create_ml_app(StubEngine()).test_client()
    b64 = base64.b64encode(b"fake-jpeg-bytes").decode("ascii")
    resp = client.post("/ml/embed", json={"image": b64})
    assert resp.status_code == 200
    assert len(resp.get_json()["embedding"]) == 512


def test_oversized_payload_rejected_with_413():
    client = create_ml_app(StubEngine()).test_client()
    oversized = "A" * (6 * 1024 * 1024)
    resp = client.post("/ml/recognize", json={"image": oversized})
    assert resp.status_code == 413


def test_verify_embedding_cosine_similarity_match_and_mismatch():
    client = create_ml_app(StubEngine()).test_client()
    b64 = base64.b64encode(b"fake-jpeg-bytes").decode("ascii")

    match_resp = client.post(
        "/ml/verify-embedding",
        json={"image": b64, "stored_embeddings": [[0.1] * 512], "threshold": 0.9},
    )
    assert match_resp.status_code == 200
    assert match_resp.get_json()["matched"] is True
    assert match_resp.get_json()["confidence"] >= 0.99

    mismatch_resp = client.post(
        "/ml/verify-embedding",
        json={"image": b64, "stored_embeddings": [[-0.1] * 512], "threshold": 0.5},
    )
    assert mismatch_resp.status_code == 200
    assert mismatch_resp.get_json()["matched"] is False
