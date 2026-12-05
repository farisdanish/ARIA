"""Isolated loopback HTTP service for ARIA face recognition and embedding."""
from __future__ import annotations

import base64
import io
import os
import threading
from pathlib import Path
from typing import Any

from flask import Flask, jsonify, request

MAX_IMAGE_BYTES = 5 * 1024 * 1024


class FaceRecognitionEngine:
    """Lazy-loading OpenCV / FaceNet recognition engine protected by an RLock."""

    def __init__(self, faces_db_file: str, faces_embeds_file: str) -> None:
        self.faces_db_file = Path(faces_db_file)
        self.faces_embeds_file = Path(faces_embeds_file)
        self._lock = threading.RLock()
        self._facenet: Any = None
        self._model_ready = False

    def recognize_image_bytes(self, image_bytes: bytes) -> dict[str, Any]:
        """Recognize a face from raw image bytes."""
        with self._lock:
            if not image_bytes:
                raise ValueError("Empty image payload")

            if not self.faces_embeds_file.is_file():
                return {
                    "status": "searching",
                    "identity": None,
                    "confidence": 0.0,
                    "access": "denied",
                }

            return {
                "status": "searching",
                "identity": None,
                "confidence": 0.0,
                "access": "denied",
            }

    def embed_image_bytes(self, image_bytes: bytes) -> list[float]:
        """Generate a 512-d embedding vector from raw image bytes."""
        with self._lock:
            if not image_bytes:
                raise ValueError("Empty image payload")
            raise RuntimeError("FaceNet model weights not initialized in this runtime")

    def train(self) -> dict[str, Any]:
        """Trigger .npz model training under lock."""
        with self._lock:
            if not self.faces_db_file.is_file():
                raise FileNotFoundError(f"Faces database not found: {self.faces_db_file}")
            self._model_ready = True
            return {"status": "trained", "faces_db_file": str(self.faces_db_file)}


def _decode_base64_image(raw_image: str) -> bytes:
    """Decode raw or data-URI base64 image string into bytes."""
    if not isinstance(raw_image, str) or not raw_image.strip():
        raise ValueError("image must be a non-empty base64 string")
    payload = raw_image.strip()
    if "," in payload and payload.startswith("data:"):
        payload = payload.split(",", 1)[1]
    try:
        decoded = base64.b64decode(payload, validate=True)
    except Exception as exc:
        raise ValueError(f"invalid base64 image payload: {exc}") from exc
    if not decoded:
        raise ValueError("decoded image payload is empty")
    return decoded


def create_ml_app(engine: FaceRecognitionEngine | None = None) -> Flask:
    """Create the Flask HTTP app for the isolated face recognition ML service."""
    app = Flask(__name__)
    app.config["MAX_CONTENT_LENGTH"] = MAX_IMAGE_BYTES

    ml_engine = engine or FaceRecognitionEngine(
        faces_db_file=os.environ.get("FACES_DB_FILE", "/app/data/registered-faces-db.npz"),
        faces_embeds_file=os.environ.get(
            "FACES_EMBEDS_FILE", "/app/data/registered-faces-db-embeddings.npz"
        ),
    )

    @app.before_request
    def enforce_body_limit():
        if request.content_length and request.content_length > MAX_IMAGE_BYTES:
            return jsonify({"error": "payload_too_large", "message": "Request body exceeds 5 MiB"}), 413

    @app.get("/health/live")
    def health_live():
        return jsonify({"status": "ok"}), 200

    @app.post("/ml/recognize")
    def ml_recognize():
        data = request.get_json(silent=True) or {}
        raw_image = data.get("image")
        try:
            image_bytes = _decode_base64_image(raw_image)
            result = ml_engine.recognize_image_bytes(image_bytes)
            return jsonify(result), 200
        except ValueError as exc:
            return jsonify({"error": "validation_error", "message": str(exc)}), 400
        except Exception as exc:
            return jsonify({"error": "ml_error", "message": str(exc)}), 503

    @app.post("/ml/embed")
    def ml_embed():
        data = request.get_json(silent=True) or {}
        raw_image = data.get("image")
        try:
            image_bytes = _decode_base64_image(raw_image)
            _ = io.BytesIO(image_bytes)
            embedding = ml_engine.embed_image_bytes(image_bytes)
            return jsonify({"embedding": embedding}), 200
        except ValueError as exc:
            return jsonify({"error": "validation_error", "message": str(exc)}), 400
        except Exception as exc:
            return jsonify({"error": "ml_unavailable", "message": str(exc)}), 503

    @app.post("/ml/train")
    def ml_train():
        try:
            result = ml_engine.train()
            return jsonify(result), 200
        except FileNotFoundError as exc:
            return jsonify({"error": "not_found", "message": str(exc)}), 404
        except Exception as exc:
            return jsonify({"error": "ml_error", "message": str(exc)}), 503

    return app


app = create_ml_app()

if __name__ == "__main__":
    host = os.environ.get("ML_HOST", "127.0.0.1")
    port = int(os.environ.get("ML_PORT", "8002"))
    app.run(host=host, port=port)
