FROM ghcr.io/home-assistant/base-python:3.14-alpine3.24
WORKDIR /app
COPY pyproject.toml ./
COPY inkdash_bridge ./inkdash_bridge
RUN pip install --no-cache-dir .
CMD ["python3", "-m", "inkdash_bridge", "serve"]
