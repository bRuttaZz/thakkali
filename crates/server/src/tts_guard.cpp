// SPDX-License-Identifier: GPL-3.0-or-later
// Linked with --wrap (see build.rs): an onnxruntime error must not unwind into Rust, which aborts.
#include <cstdio>
#include <exception>

extern "C" {
const void *__real_SherpaOnnxOfflineTtsGenerateWithConfig(const void *, const char *, const void *, void *, void *);

const void *__wrap_SherpaOnnxOfflineTtsGenerateWithConfig(const void *tts, const char *text, const void *cfg,
                                                          void *callback, void *arg) {
  try {
    return __real_SherpaOnnxOfflineTtsGenerateWithConfig(tts, text, cfg, callback, arg);
  } catch (const std::exception &e) {
    std::fprintf(stderr, "tts: %s\n", e.what());
  } catch (...) {
    std::fprintf(stderr, "tts: unknown exception\n");
  }
  return nullptr;
}
}
