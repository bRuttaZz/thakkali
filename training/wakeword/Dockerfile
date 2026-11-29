# SPDX-License-Identifier: GPL-3.0-or-later
# Wake word training environment (CPU). openWakeWord is installed without its TensorFlow extras.
FROM python:3.10-slim-bookworm
RUN apt-get update && apt-get install -y --no-install-recommends ffmpeg curl \
    && rm -rf /var/lib/apt/lists/*
COPY requirements.txt /tmp/
RUN pip install --no-cache-dir -r /tmp/requirements.txt \
    && pip install --no-cache-dir --no-deps openwakeword==0.6.0
ARG OWW=/usr/local/lib/python3.10/site-packages/openwakeword/resources/models
RUN mkdir -p $OWW && for m in melspectrogram embedding_model; do \
      curl -sSfL -o $OWW/$m.onnx https://github.com/dscripka/openWakeWord/releases/download/v0.5.1/$m.onnx; done \
    && python -c "import openwakeword.train, piper, huggingface_hub"
