from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parent.parent


@pytest.fixture
def example_options_path() -> Path:
    return ROOT / "dev" / "options.example.json"
