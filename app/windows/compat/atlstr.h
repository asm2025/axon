// Minimal CA2W/CW2A compatibility header, used only when the Visual Studio installation has no
// ATL headers. flutter_secure_storage_windows needs only these two string conversions.
#pragma once

#include <windows.h>

#include <string>

class CA2W {
 public:
  explicit CA2W(const char* source, UINT code_page = CP_ACP) : m_psz(nullptr) {
    if (source == nullptr) {
      return;
    }
    const int length = MultiByteToWideChar(code_page, 0, source, -1, nullptr, 0);
    if (length <= 0) {
      return;
    }
    buffer_.resize(static_cast<size_t>(length));
    MultiByteToWideChar(code_page, 0, source, -1, buffer_.data(), length);
    m_psz = buffer_.data();
  }

  operator const wchar_t*() const { return buffer_.c_str(); }
  wchar_t* m_psz;

 private:
  std::wstring buffer_;
};

class CW2A {
 public:
  explicit CW2A(const wchar_t* source, UINT code_page = CP_ACP) : m_psz(nullptr) {
    if (source == nullptr) {
      return;
    }
    const int length = WideCharToMultiByte(code_page, 0, source, -1, nullptr, 0,
                                           nullptr, nullptr);
    if (length <= 0) {
      return;
    }
    buffer_.resize(static_cast<size_t>(length));
    WideCharToMultiByte(code_page, 0, source, -1, buffer_.data(), length,
                        nullptr, nullptr);
    m_psz = buffer_.data();
  }

  operator const char*() const { return buffer_.c_str(); }
  char* m_psz;

 private:
  std::string buffer_;
};
