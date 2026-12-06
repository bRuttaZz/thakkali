# SPDX-License-Identifier: GPL-3.0-or-later
# Wake word training. Every step runs in Docker; all data lands in data/ (git-ignored).
# Jobs run one at a time and each container is capped at MEM of RAM. `make help` lists the targets.

NAME        ?= hey_thakkali
IMAGE       ?= thakkali-wakeword
ACAV_HOURS  ?= 500
SHARDS      ?= 1
EN_POS      ?= 20000
EN_NEG      ?= 20000
ML_POS      ?= 3000
ML_NEG      ?= 4000
STEPS       ?= 50000
LAYER       ?= 128
NEG_WEIGHT  ?= 1500
THRESHOLD   ?= 0.7
N           ?= 30
MIC         ?= pulse
SECS        ?= 3
KIND        ?= positive
OWN         ?= 1
MEM         ?= 6g
BASE        ?= ../../models/wakeword/$(NAME).onnx
FT_STEPS    ?= 2000
FT_LR       ?= 0.00001
REPLAY_POS  ?= 1000
REPLAY_NEG  ?= 2000
SYNTH_SHARE ?= 0.2
MODELS      ?= out/$(NAME).onnx
FT_NEG_WEIGHT ?= 150
# hey_thakkali uses data/ and phrases/ directly; any other NAME gets its own data/NAME and phrases/NAME
WORD_DIR    := $(if $(filter hey_thakkali,$(NAME)),data,data/$(NAME))
PHRASES     := $(if $(filter hey_thakkali,$(NAME)),phrases,phrases/$(NAME))
CLIPS       := $(WORD_DIR)/clips

USER_ID := $(shell id -u):$(shell id -g)
TTY  := $(shell [ -t 0 ] && echo -it)
RUN   = docker run --rm --init $(TTY) --memory $(MEM) --memory-swap $(MEM) -u $(USER_ID) \
        -e HOME=/work/data/home -e HF_HOME=/work/data/hf -e WORD_DIR=$(WORD_DIR) -e PHRASES=$(PHRASES) -e PYTHONUNBUFFERED=1 -e PYTHONDONTWRITEBYTECODE=1 \
        -v $(CURDIR):/work -w /work $(DOCKER_ARGS) $(IMAGE)
PY    = $(RUN) python -I

.PHONY: help all image fetch synth synth-en synth-ml import split prune record record-negative \
        features train finetune compare test install stats shell clean-synth clean-features clean

help:            ## show this help
	@grep -E '^[a-z-]+:.*## ' $(MAKEFILE_LIST) | awk -F':.*## ' '{printf "  make %-16s %s\n", $$1, $$2}'

all: fetch synth prune features train test   ## everything, from downloads to a tested model

image:           ## build the training image
	@docker image inspect $(IMAGE) >/dev/null 2>&1 || docker build -t $(IMAGE) .

fetch: image     ## download TTS voices, noise, room responses and negative features
	$(PY) scripts/fetch.py --acav-hours $(ACAV_HOURS) --audioset-shards $(SHARDS)

synth: synth-en synth-ml   ## generate all synthetic clips

synth-en: image  ## English multi-speaker Piper (904 voices), Kerala-style phonetic spellings
	$(PY) scripts/synth.py en --pos $(EN_POS) --neg $(EN_NEG)

synth-ml: image  ## Malayalam Piper voices (arjun, meera)
	$(PY) scripts/synth.py ml --pos $(ML_POS) --neg $(ML_NEG)

import: image    ## cut audio in data/inbox/{positive,negative}/ into one clip per take
	$(PY) scripts/clips.py import

record:          ## record N takes of the wake word into data/unchecked/positive/ (check them, then `make import`)
	WORD_DIR=$(WORD_DIR) WAKE="$(subst _, ,$(NAME))" MIC=$(MIC) SECS=$(SECS) scripts/record.sh positive $(N)

record-negative: ## record N takes of near misses into data/unchecked/negative/ ("thakkali" alone, names, chatter)
	WORD_DIR=$(WORD_DIR) WAKE="$(subst _, ,$(NAME))" MIC=$(MIC) SECS=$(SECS) scripts/record.sh negative $(N)

split: DOCKER_ARGS += -v "$$(realpath "$(FILE)")":/in/recording:ro
split: image     ## cut a long recording FILE=... into takes in data/unchecked/KIND/ (KIND=negative; OWN=0 if not your voice)
	@test -f "$(FILE)" || { echo 'usage: make split FILE=path/to/recording.wav [KIND=negative] [OWN=0]'; exit 1; }
	$(PY) scripts/clips.py split /in/recording $(KIND) "$(FILE)" $(if $(filter 1,$(OWN)),rec-)

prune: image     ## move silent or noise-only synthetic clips to data/rejected/
	$(PY) scripts/clips.py prune

stats: image     ## count clips per source
	$(PY) scripts/clips.py stats

features: image  ## augment clips (noise, reverb, EQ) and compute openWakeWord features
	$(PY) scripts/train.py features

train: image     ## train and export out/$(NAME).onnx
	$(PY) scripts/train.py train --name $(NAME) --steps $(STEPS) --layer $(LAYER) --negative-weight $(NEG_WEIGHT)

finetune: DOCKER_ARGS += -v "$$(realpath "$(BASE)")":/in/base.onnx:ro
finetune: image  ## train BASE (the installed model) further on your recordings -> out/$(NAME).onnx, compared with BASE
	@test -f "$(BASE)" || { echo "no model at BASE=$(BASE)"; exit 1; }
	$(PY) scripts/train.py finetune --name $(NAME) --base /in/base.onnx --steps $(FT_STEPS) --lr $(FT_LR) \
	  --negative-weight $(FT_NEG_WEIGHT) --replay-pos $(REPLAY_POS) --replay-neg $(REPLAY_NEG) --synth-share $(SYNTH_SHARE) --threshold $(THRESHOLD)

compare: DOCKER_ARGS += -v "$$(realpath "$(BASE)")":/in/base.onnx:ro
compare: image   ## BASE next to MODELS="out/a.onnx out/b.onnx" (files under out/) on the fine-tuning sets; THRESHOLD=0.8 to try another
	@test -f "$(BASE)" || { echo "no model at BASE=$(BASE)"; exit 1; }
	$(PY) scripts/train.py compare --base /in/base.onnx --models $(MODELS) \
	  --replay-pos $(REPLAY_POS) --replay-neg $(REPLAY_NEG) --threshold $(THRESHOLD)

test: image      ## recall, false wakes per hour (by patience), scores for data/test/*.wav
	$(PY) scripts/train.py test --name $(NAME) --threshold $(THRESHOLD)

install:         ## copy the model into the repo's models/wakeword/
	cp out/$(NAME).onnx ../../models/wakeword/$(NAME).onnx
	@echo "set [wake] model = \"../models/wakeword/$(NAME).onnx\" in config/client.toml"

shell: image     ## shell in the training container
	$(RUN) bash

clean-synth:     ## delete synthetic clips (keeps recordings and imports)
	rm -rf $(CLIPS)/*/piper_*

clean-features:  ## delete computed features (forces `make features`)
	rm -rf $(WORD_DIR)/work

clean:           ## delete everything except recordings, imports and downloads
	rm -rf $(WORD_DIR)/work out/$(NAME).onnx $(CLIPS)/*/piper_*
