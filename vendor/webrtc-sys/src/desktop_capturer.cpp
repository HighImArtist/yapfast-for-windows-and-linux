/*
 * Copyright 2025 LiveKit, Inc.
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *     http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

#include <atomic>
#include "livekit/desktop_capturer.h"

#include "modules/desktop_capture/desktop_capture_options.h"
#if defined(_WIN64)
#include "modules/desktop_capture/win/screen_capture_utils.h"
#endif
#if defined(_WIN64) || defined(WEBRTC_USE_X11) || defined(WEBRTC_USE_PIPEWIRE)
#include "modules/desktop_capture/desktop_and_cursor_composer.h"
#endif

using SourceList = webrtc::DesktopCapturer::SourceList;

namespace livekit_ffi {

std::unique_ptr<DesktopCapturer> new_desktop_capturer(
    DesktopCapturerOptions options) {
  webrtc::DesktopCaptureOptions webrtc_options =
      webrtc::DesktopCaptureOptions::CreateDefault();
#if defined(_WIN64)
  const bool compose_cursor =
      options.include_cursor && options.source_type == SourceType::Screen;
#elif defined(WEBRTC_USE_PIPEWIRE)
  // Compose the cursor from PipeWire metadata on Wayland and from X11 on X11.
  const bool compose_cursor = options.include_cursor;
#elif defined(WEBRTC_USE_X11)
  // X11 supplies the cursor separately from the captured pixels.
  const bool compose_cursor = options.include_cursor &&
                              !webrtc::DesktopCapturer::IsRunningUnderWayland();
#else
  const bool compose_cursor = false;
#endif
#if defined(WEBRTC_MAC) && !defined(WEBRTC_IOS)
  webrtc_options.set_allow_sck_capturer(true);
  webrtc_options.set_allow_sck_system_picker(options.allow_sck_system_picker);
#endif /* defined(WEBRTC_MAC) && !defined(WEBRTC_IOS) */
#ifdef _WIN64
  switch (options.source_type) {
    case SourceType::Screen:
      webrtc_options.set_allow_wgc_screen_capturer(true);
      break;
    case SourceType::Window:
      webrtc_options.set_allow_wgc_window_capturer(true);
      // https://github.com/webrtc-sdk/webrtc/blob/m137_release/modules/desktop_capture/desktop_capture_options.h#L133-L142
      webrtc_options.set_enumerate_current_process_windows(false);
      break;
    default:
      break;
  }
  webrtc_options.set_allow_directx_capturer(true);
#endif /* _WIN64 */
#ifdef WEBRTC_USE_PIPEWIRE
  webrtc_options.set_allow_pipewire(true);
#endif /* WEBRTC_USE_PIPEWIRE */

  webrtc_options.set_prefer_cursor_embedded(options.include_cursor &&
                                            !compose_cursor);

  std::unique_ptr<webrtc::DesktopCapturer> capturer = nullptr;
  switch (options.source_type) {
    case SourceType::Window:
      capturer = webrtc::DesktopCapturer::CreateWindowCapturer(webrtc_options);
      break;
    case SourceType::Screen:
      capturer = webrtc::DesktopCapturer::CreateScreenCapturer(webrtc_options);
      break;
    case SourceType::Generic:
      capturer = webrtc::DesktopCapturer::CreateGenericCapturer(webrtc_options);
      break;
    default:
      return nullptr;
  }

#if defined(_WIN64)
  if (options.source_type == SourceType::Screen) {
    // DXGI can expose only a subset of the active displays on hybrid GPUs.
    // Use GDI for enumeration and capture if the preferred backend misses any.
    SourceList active_screens;
    SourceList captured_screens;
    if (webrtc::GetScreenList(&active_screens) &&
        (!capturer || !capturer->GetSourceList(&captured_screens) ||
         captured_screens.size() < active_screens.size())) {
      webrtc_options.set_allow_wgc_screen_capturer(false);
      webrtc_options.set_allow_directx_capturer(false);
      capturer = webrtc::DesktopCapturer::CreateScreenCapturer(webrtc_options);
    }
  }
#endif

  if (!capturer) {
    return nullptr;
  }
#if defined(_WIN64) || defined(WEBRTC_USE_X11) || defined(WEBRTC_USE_PIPEWIRE)
  if (compose_cursor) {
    capturer = std::make_unique<webrtc::DesktopAndCursorComposer>(
        std::move(capturer), webrtc_options);
  }
#endif
  return std::make_unique<DesktopCapturer>(std::move(capturer));
}

// Yapfast patch: PipeWire asks the desktop for 60 frames a second unless told
// otherwise, and the Rust wrapper gives no way to reach a capturer's own
// setter, so the rate wanted is one for every capturer.
static std::atomic<uint32_t> wanted_frame_rate{0};

void set_desktop_max_frame_rate(uint32_t fps) {
  wanted_frame_rate.store(fps);
}

// Yapfast patch: which of libwebrtc's capturers gave the last frame. Windows
// falls back from one to another without saying so.
static std::atomic<uint32_t> last_capturer{0};

uint32_t desktop_capturer_id() {
  return last_capturer.load();
}

void DesktopCapturer::apply_max_frame_rate() const {
  // Asked again before every frame: the prebuilt libwebrtc forgets a rate
  // set before PipeWire is connected. One it already has costs a comparison.
  const uint32_t fps = wanted_frame_rate.load();
  if (fps != 0) {
    capturer->SetMaxFrameRate(fps);
  }
}

void DesktopCapturer::start(
    rust::Box<DesktopCapturerCallbackWrapper> callback) {
  this->callback = std::move(callback);
  apply_max_frame_rate();
  capturer->Start(this);
}

void DesktopCapturer::OnCaptureResult(
    webrtc::DesktopCapturer::Result result,
    std::unique_ptr<webrtc::DesktopFrame> frame) {
  CaptureResult ret_result = CaptureResult::ErrorPermanent;
  switch (result) {
    case webrtc::DesktopCapturer::Result::SUCCESS:
      ret_result = CaptureResult::Success;
      if (frame) {
        last_capturer.store(frame->capturer_id());
      }
      break;
    case webrtc::DesktopCapturer::Result::ERROR_PERMANENT:
      ret_result = CaptureResult::ErrorPermanent;
      break;
    case webrtc::DesktopCapturer::Result::ERROR_TEMPORARY:
      ret_result = CaptureResult::ErrorTemporary;
      break;
    default:
      break;
  }
  if (callback) {
    (*callback)->on_capture_result(
        ret_result, std::make_unique<DesktopFrame>(std::move(frame)));
  }
}

rust::Vec<Source> DesktopCapturer::get_source_list() const {
  SourceList list{};
  bool res = capturer->GetSourceList(&list);
  rust::Vec<Source> source_list{};
  if (res) {
    for (auto& source : list) {
      source_list.push_back(Source{static_cast<uint64_t>(source.id),
                                   source.title, source.display_id});
    }
  }
  return source_list;
}
}  // namespace livekit_ffi
