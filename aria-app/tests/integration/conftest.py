"""Integration-test-specific conftest.

Ensures DEVICE_API_TOKEN is always set in app.config regardless of Python import
ordering, because `config.py` reads os.environ at class-definition time.
"""
import pytest

_TOKEN = 'test-device-token'


@pytest.fixture(autouse=True)
def configure_device_api_token(app):
    """Ensure the app fixture carries DEVICE_API_TOKEN for integration tests."""
    app.config['DEVICE_API_TOKEN'] = _TOKEN
    yield app
