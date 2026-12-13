"""Isolated loopback HTTP service for ARIA face recognition, embedding, and training."""
from __future__ import annotations

import base64
import hmac
import os
import threading
from pathlib import Path
from typing import Any

import numpy as np
from flask import Flask, jsonify, request

MAX_IMAGE_BYTES = 5 * 1024 * 1024
DEFAULT_CONFIDENCE_THRESHOLD = float(os.environ.get("FACE_CONFIDENCE_THRESHOLD", "0.85"))


def cosine_similarity(a: list[float] | np.ndarray, b: list[float] | np.ndarray) -> float:
    """Compute cosine similarity between two embedding vectors using numpy."""
    a_vec = np.asarray(a, dtype=np.float32)
    b_vec = np.asarray(b, dtype=np.float32)
    denom = float(np.linalg.norm(a_vec) * np.linalg.norm(b_vec))
    if denom == 0.0:
        return 0.0
    return float(np.dot(a_vec, b_vec) / denom)


class FaceRecognitionEngine:
    """Lazy-loading OpenCV Haar + Keras-FaceNet + SGD recognition engine protected by an RLock."""

    def __init__(
        self,
        faces_db_file: str,
        faces_embeds_file: str,
        faces_db_path: str = "/app/data/MalaysianFacesDB",
    ) -> None:
        self.faces_db_file = Path(faces_db_file)
        self.faces_embeds_file = Path(faces_embeds_file)
        self.faces_db_path = Path(faces_db_path)
        self._lock = threading.RLock()
        self._haar_cascade: Any = None
        self._facenet: Any = None
        self._model: Any = None
        self._label_encoder: Any = None
        self._normalizer: Any = None

    def _ensure_haar(self):
        import cv2

        if self._haar_cascade is None:
            self._haar_cascade = cv2.CascadeClassifier(
                cv2.samples.findFile(cv2.data.haarcascades + "haarcascade_frontalface_default.xml")
            )
        return cv2, self._haar_cascade

    def _ensure_facenet(self) -> Any:
        if self._facenet is None:
            from keras_facenet import FaceNet

            self._facenet = FaceNet()
        return self._facenet

    def _decode_frame(self, image_bytes: bytes) -> np.ndarray:
        cv2, _ = self._ensure_haar()
        arr = np.frombuffer(image_bytes, np.uint8)
        frame = cv2.imdecode(arr, cv2.IMREAD_COLOR)
        if frame is None:
            raise ValueError("Invalid image payload structure")
        return frame

    def _extract_face_160(self, frame: np.ndarray) -> np.ndarray | None:
        from PIL import Image

        _, cascade = self._ensure_haar()
        faces = cascade.detectMultiScale(frame, 1.1, 4)
        if len(faces) == 0:
            return None
        x1, y1, w, h = faces[0]
        x1, y1 = abs(int(x1)), abs(int(y1))
        crop = frame[y1 : y1 + int(h), x1 : x1 + int(w)]
        resized = Image.fromarray(crop).resize((160, 160))
        return np.asarray(resized)

    def load_trained_model(self, force_reload: bool = False) -> bool:
        from sklearn.linear_model import SGDClassifier
        from sklearn.preprocessing import LabelEncoder, Normalizer

        if not self.faces_embeds_file.is_file():
            return False

        with self._lock:
            if self._model is not None and not force_reload:
                return True
            data = np.load(str(self.faces_embeds_file))
            train_x, train_y = data["arr_0"], data["arr_1"]
            normalizer = Normalizer(norm="l2")
            train_x = normalizer.transform(train_x)
            label_encoder = LabelEncoder()
            train_y_enc = label_encoder.fit_transform(train_y)
            model = SGDClassifier(loss="log_loss")
            model.fit(train_x, train_y_enc)
            self._normalizer = normalizer
            self._label_encoder = label_encoder
            self._model = model
            return True

    def embed_image_bytes(self, image_bytes: bytes) -> list[float]:
        """Generate a 512-d FaceNet embedding vector from raw image bytes."""
        with self._lock:
            if not image_bytes:
                raise ValueError("Empty image payload")
            frame = self._decode_frame(image_bytes)
            face = self._extract_face_160(frame)
            if face is None:
                raise ValueError("No face detected in frame")
            facenet = self._ensure_facenet()
            embedding = facenet.embeddings(np.expand_dims(face, axis=0))[0]
            return [float(x) for x in embedding]

    def recognize_image_bytes(
        self, image_bytes: bytes, threshold: float = DEFAULT_CONFIDENCE_THRESHOLD
    ) -> dict[str, Any]:
        """Detect and recognize a face from raw image bytes."""
        with self._lock:
            if not image_bytes:
                raise ValueError("Empty image payload")
            if not self.load_trained_model():
                return {
                    "status": "searching",
                    "identity": None,
                    "confidence": 0.0,
                    "access": "denied",
                }
            frame = self._decode_frame(image_bytes)
            face = self._extract_face_160(frame)
            if face is None:
                return {
                    "status": "searching",
                    "identity": None,
                    "confidence": 0.0,
                    "access": "denied",
                }
            facenet = self._ensure_facenet()
            emb = facenet.embeddings(np.expand_dims(face, axis=0))[0]
            emb_norm = self._normalizer.transform([emb])
            yhat_class = self._model.predict(emb_norm)
            yhat_prob = self._model.predict_proba(emb_norm)
            prob = float(yhat_prob[0, yhat_class[0]])
            identity = str(self._label_encoder.inverse_transform(yhat_class)[0])
            if prob >= threshold:
                return {
                    "status": "success",
                    "identity": identity,
                    "confidence": prob,
                    "access": "granted",
                }
            return {
                "status": "success",
                "identity": "Unknown",
                "confidence": prob,
                "access": "denied",
            }

    def verify_against_embeddings(
        self,
        image_bytes: bytes,
        stored_embeddings: list[list[float]],
        threshold: float = 0.65,
    ) -> dict[str, Any]:
        """Verify a frame against per-guest stored 512-d embeddings using cosine similarity."""
        if not stored_embeddings:
            return {"matched": False, "confidence": 0.0}
        probe = self.embed_image_bytes(image_bytes)
        best = max(cosine_similarity(probe, ref) for ref in stored_embeddings)
        return {"matched": best >= threshold, "confidence": best}

    def train(self) -> dict[str, Any]:
        """Extract faces from FACES_DB_PATH/{train,test}, compute embeddings, save .npz, and reload."""
        with self._lock:
            train_dir = self.faces_db_path / "train"
            test_dir = self.faces_db_path / "test"
            if not train_dir.is_dir():
                raise FileNotFoundError(f"Training directory not found: {train_dir}")

            cv2, _ = self._ensure_haar()
            facenet = self._ensure_facenet()

            def _load_split(split_dir: Path) -> tuple[np.ndarray, np.ndarray]:
                xs, ys = [], []
                if not split_dir.is_dir():
                    return np.array(xs), np.array(ys)
                for subdir in sorted(split_dir.iterdir()):
                    if not subdir.is_dir():
                        continue
                    for img_file in sorted(subdir.iterdir()):
                        if not img_file.is_file():
                            continue
                        frame = cv2.imread(str(img_file))
                        if frame is None:
                            continue
                        rgb = cv2.cvtColor(frame, cv2.COLOR_BGR2RGB)
                        face = self._extract_face_160(rgb)
                        if face is not None:
                            xs.append(face)
                            ys.append(subdir.name)
                return np.array(xs), np.array(ys)

            train_x, train_y = _load_split(train_dir)
            test_x, test_y = _load_split(test_dir)
            if len(train_x) == 0:
                raise ValueError("No training faces extracted")

            self.faces_db_file.parent.mkdir(parents=True, exist_ok=True)
            np.savez_compressed(str(self.faces_db_file), train_x, train_y, test_x, test_y)

            train_embs = np.array([facenet.embeddings(np.expand_dims(f, axis=0))[0] for f in train_x])
            test_embs = (
                np.array([facenet.embeddings(np.expand_dims(f, axis=0))[0] for f in test_x])
                if len(test_x) > 0
                else np.array([])
            )
            self.faces_embeds_file.parent.mkdir(parents=True, exist_ok=True)
            np.savez_compressed(str(self.faces_embeds_file), train_embs, train_y, test_embs, test_y)

            self._model = None
            self.load_trained_model(force_reload=True)
            return {
                "status": "trained",
                "train_samples": len(train_x),
                "faces_db_file": str(self.faces_db_file),
            }


def _decode_base64_image(raw_image: str) -> bytes:
    """Decode raw or data-URI base64 image string into bytes."""
    if not isinstance(raw_image, str) or not raw_image.strip():
        raise ValueError("image must be a non-empty base64 string")
    payload = raw_image.strip()
    if "," in payload and payload.startswith("data:"):
        payload = payload.split(",", 1)[1]
    try:
        decoded = base64.b64decode(payload, validate=True)
    except (ValueError, TypeError) as exc:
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
        faces_db_path=os.environ.get("FACES_DB_PATH", "/app/data/MalaysianFacesDB"),
    )

    @app.before_request
    def enforce_body_limit():
        if request.content_length and request.content_length > MAX_IMAGE_BYTES:
            return jsonify({"error": "payload_too_large", "message": "Request body exceeds 5 MiB"}), 413
        expected_token = os.environ.get("ML_INTERNAL_TOKEN", "").strip()
        if expected_token and request.path.startswith("/ml/"):
            auth_header = request.headers.get("Authorization", "")
            provided = auth_header[7:].strip() if auth_header.startswith("Bearer ") else ""
            if not provided or not hmac.compare_digest(provided, expected_token):
                return jsonify({"error": "unauthorized", "message": "Invalid ML internal token"}), 401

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
        except (RuntimeError, OSError, ImportError, KeyError, TypeError) as exc:
            return jsonify({"error": "ml_error", "message": str(exc)}), 503

    @app.post("/ml/embed")
    def ml_embed():
        data = request.get_json(silent=True) or {}
        raw_image = data.get("image")
        try:
            image_bytes = _decode_base64_image(raw_image)
            embedding = ml_engine.embed_image_bytes(image_bytes)
            return jsonify({"embedding": embedding}), 200
        except ValueError as exc:
            return jsonify({"error": "validation_error", "message": str(exc)}), 400
        except (RuntimeError, OSError, ImportError, KeyError, TypeError) as exc:
            return jsonify({"error": "ml_unavailable", "message": str(exc)}), 503

    @app.post("/ml/verify-embedding")
    def ml_verify_embedding():
        data = request.get_json(silent=True) or {}
        raw_image = data.get("image")
        stored = data.get("stored_embeddings") or []
        threshold = float(data.get("threshold", 0.65))
        try:
            image_bytes = _decode_base64_image(raw_image)
            result = ml_engine.verify_against_embeddings(image_bytes, stored, threshold=threshold)
            return jsonify(result), 200
        except ValueError as exc:
            return jsonify({"error": "validation_error", "message": str(exc)}), 400
        except (RuntimeError, OSError, ImportError, KeyError, TypeError) as exc:
            return jsonify({"error": "ml_error", "message": str(exc)}), 503

    @app.post("/ml/train")
    def ml_train():
        try:
            result = ml_engine.train()
            return jsonify(result), 200
        except FileNotFoundError as exc:
            return jsonify({"error": "not_found", "message": str(exc)}), 404
        except ValueError as exc:
            return jsonify({"error": "validation_error", "message": str(exc)}), 400
        except (RuntimeError, OSError, ImportError, KeyError, TypeError) as exc:
            return jsonify({"error": "ml_error", "message": str(exc)}), 503

    return app


app = create_ml_app()

if __name__ == "__main__":
    host = os.environ.get("ML_HOST", "127.0.0.1")
    port = int(os.environ.get("ML_PORT", "8002"))
    app.run(host=host, port=port)
