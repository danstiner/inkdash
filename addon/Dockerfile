FROM ghcr.io/home-assistant/base-python:3.14-alpine3.24
WORKDIR /app
COPY pyproject.toml ./
COPY inkdash_bridge ./inkdash_bridge
RUN pip install --no-cache-dir .
# s6-overlay (the base image's init) hides the container's environment from the command;
# with-contenv restores it, SUPERVISOR_TOKEN included.
CMD ["/usr/bin/with-contenv", "python3", "-m", "inkdash_bridge", "serve"]
