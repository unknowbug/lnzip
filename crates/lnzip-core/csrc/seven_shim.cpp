// 7-Zip 解压后端：C 接口层。
//
// 设计（与 2.0.x 的 libarchive 版本相比，只换"谁来解析"，不换"谁来落盘"）：
//
//   lib7z.so（我们随包分发的私有副本，26.06 构建）
//     ├─ GetNumberOfFormats / GetHandlerProperty2  → 枚举 handler
//     ├─ CreateObject(clsid, IID_IInArchive)       → 打开档案
//     ├─ GetNumberOfMethods / GetMethodProperty / CreateDecoder  → 由我们包成
//        ICompressCodecsInfo 注入 handler（SetCompressCodecsInfo）
//     └─ IArchiveExtractCallback::GetStream        → **落盘路径由我们决定**
//
// 于是"选中目录作为解压根"只是路径改写：不解到别处、不搬移、不删除。
// 这里只暴露 C ABI，Rust 侧用 unsafe extern 调用。

#include "CPP/Common/MyInitGuid.h"
#include "CPP/Common/MyWindows.h"
#include "CPP/Windows/PropVariant.h"
#include "CPP/Windows/DLL.h"
#include "CPP/7zip/Archive/IArchive.h"
#include "CPP/7zip/ICoder.h"
#include "CPP/7zip/IPassword.h"
#include "CPP/7zip/PropID.h"
#include "CPP/Common/MyCom.h"
#include "CPP/Common/MyString.h"
#include "CPP/Common/UTFConvert.h"
#include "CPP/7zip/Common/FileStreams.h"

#include <cstdio>
#include <cstring>
#include <string>
#include <vector>

using namespace NWindows;

namespace {

// ---- lib7z.so 导出的符号 -------------------------------------------------
typedef HRESULT (*Fn_CreateObject)(const GUID *, const GUID *, void **);
typedef HRESULT (*Fn_GetNumberOfFormats)(UInt32 *);
typedef HRESULT (*Fn_GetHandlerProperty2)(UInt32, PROPID, PROPVARIANT *);
typedef HRESULT (*Fn_GetNumberOfMethods)(UInt32 *);
typedef HRESULT (*Fn_GetMethodProperty)(UInt32, PROPID, PROPVARIANT *);
typedef HRESULT (*Fn_CreateDecoder)(UInt32, const GUID *, void **);
typedef HRESULT (*Fn_CreateEncoder)(UInt32, const GUID *, void **);

struct Module {
  NDLL::CLibrary lib;
  Fn_CreateObject create_object = nullptr;
  Fn_GetNumberOfFormats num_formats = nullptr;
  Fn_GetHandlerProperty2 handler_prop = nullptr;
  Fn_GetNumberOfMethods num_methods = nullptr;
  Fn_GetMethodProperty method_prop = nullptr;
  Fn_CreateDecoder create_decoder = nullptr;
  Fn_CreateEncoder create_encoder = nullptr;

  bool Load(const char *path) {
    if (!lib.Load(path)) return false;
    create_object = (Fn_CreateObject)(void *)::GetProcAddress(lib.Get_HMODULE(), "CreateObject");
    num_formats = (Fn_GetNumberOfFormats)(void *)::GetProcAddress(lib.Get_HMODULE(), "GetNumberOfFormats");
    handler_prop = (Fn_GetHandlerProperty2)(void *)::GetProcAddress(lib.Get_HMODULE(), "GetHandlerProperty2");
    num_methods = (Fn_GetNumberOfMethods)(void *)::GetProcAddress(lib.Get_HMODULE(), "GetNumberOfMethods");
    method_prop = (Fn_GetMethodProperty)(void *)::GetProcAddress(lib.Get_HMODULE(), "GetMethodProperty");
    create_decoder = (Fn_CreateDecoder)(void *)::GetProcAddress(lib.Get_HMODULE(), "CreateDecoder");
    create_encoder = (Fn_CreateEncoder)(void *)::GetProcAddress(lib.Get_HMODULE(), "CreateEncoder");
    return create_object && num_formats && handler_prop;
  }
};

Module &module() {
  static Module m;
  static bool tried = false;
  if (!tried) {
    tried = true;
    // 顺序：环境变量指定 → 可执行文件旁边 → 系统
    const char *cands[] = {nullptr, "lib7z.so", "/usr/lib/lnzip/lib7z.so", "lib7z.so.13", nullptr};
    if (const char *env = getenv("LNZIP_7Z_LIB")) cands[0] = env;
    for (const char *c : cands) {
      if (c && m.Load(c)) break;
    }
  }
  return m;
}

// ---- 把 lib7z.so 的编解码器包成 ICompressCodecsInfo ---------------------
class CodecsInfo Z7_final : public ICompressCodecsInfo, public CMyUnknownImp {
  Z7_IFACES_IMP_UNK_1(ICompressCodecsInfo)
 public:
  Module *m = nullptr;
};

Z7_COM7F_IMF(CodecsInfo::GetNumMethods(UInt32 *numMethods)) {
  if (!numMethods) return E_INVALIDARG;
  *numMethods = 0;
  if (!m || !m->num_methods) return S_OK;
  return m->num_methods(numMethods);
}

Z7_COM7F_IMF(CodecsInfo::GetProperty(UInt32 index, PROPID propID, PROPVARIANT *value)) {
  if (!value) return E_INVALIDARG;
  if (!m || !m->method_prop) return E_NOTIMPL;
  return m->method_prop(index, propID, value);
}

Z7_COM7F_IMF(CodecsInfo::CreateDecoder(UInt32 index, const GUID *iid, void **coder)) {
  if (!coder) return E_INVALIDARG;
  *coder = nullptr;
  if (!m || !m->create_decoder) return E_NOTIMPL;
  return m->create_decoder(index, iid, coder);
}

Z7_COM7F_IMF(CodecsInfo::CreateEncoder(UInt32 index, const GUID *iid, void **coder)) {
  if (!coder) return E_INVALIDARG;
  *coder = nullptr;
  if (!m || !m->create_encoder) return E_NOTIMPL;
  return m->create_encoder(index, iid, coder);
}

// ---- 打开回调（含口令）--------------------------------------------------
class OpenCb Z7_final : public IArchiveOpenCallback,
                        public ICryptoGetTextPassword,
                        public CMyUnknownImp {
  Z7_IFACES_IMP_UNK_2(IArchiveOpenCallback, ICryptoGetTextPassword)
 public:
  bool has_pw = false;
  UString pw;
};

Z7_COM7F_IMF(OpenCb::SetTotal(const UInt64 *, const UInt64 *)) { return S_OK; }
Z7_COM7F_IMF(OpenCb::SetCompleted(const UInt64 *, const UInt64 *)) { return S_OK; }
Z7_COM7F_IMF(OpenCb::CryptoGetTextPassword(BSTR *out)) {
  if (!out) return E_INVALIDARG;
  if (!has_pw) return E_ABORT;
  return StringToBstr(pw, out);
}

// ---- 解压回调：GetStream 决定落盘路径 -----------------------------------
class ExtractCb Z7_final : public IArchiveExtractCallback,
                           public ICryptoGetTextPassword,
                           public CMyUnknownImp {
  Z7_IFACES_IMP_UNK_3(IArchiveExtractCallback, IProgress, ICryptoGetTextPassword)
 public:
  CMyComPtr<IInArchive> archive;
  CMyComPtr<ISequentialOutStream> out;
  CMyComPtr<IOutStream> out_file;
  // Rust 侧回调：给出条目 index → 目标路径（UTF-8），空串表示跳过
  char *(*pick_path)(void *user, unsigned index) = nullptr;
  unsigned (*on_data)(void *user, unsigned index, const void *data, unsigned len) = nullptr;
  void *user = nullptr;
  unsigned current = 0;

  bool has_pw = false;
  UString pw;
  bool canceled = false;
};

Z7_COM7F_IMF(ExtractCb::SetTotal(UInt64)) { return S_OK; }
Z7_COM7F_IMF(ExtractCb::SetCompleted(const UInt64 *)) { return canceled ? E_ABORT : S_OK; }

// 自定义输出流：把数据交给 Rust 侧回调（Rust 负责写盘）
class RustOutStream Z7_final : public ISequentialOutStream, public CMyUnknownImp {
  Z7_IFACES_IMP_UNK_1(ISequentialOutStream)
 public:
  ExtractCb *cb = nullptr;
  unsigned index = 0;
};

Z7_COM7F_IMF(RustOutStream::Write(const void *data, UInt32 size, UInt32 *processed)) {
  if (processed) *processed = 0;
  if (!cb || !cb->on_data) return S_FALSE;
  const unsigned ok = cb->on_data(cb->user, index, data, size);
  if (!ok) return E_ABORT;
  if (processed) *processed = size;
  return S_OK;
}

Z7_COM7F_IMF(ExtractCb::GetStream(UInt32 index, ISequentialOutStream **outStream,
                                  Int32 askExtractMode)) {
  *outStream = nullptr;
  current = index;
  if (askExtractMode != NArchive::NExtract::NAskMode::kExtract) return S_OK;
  if (!pick_path) return S_OK;
  char *target = pick_path(user, index);
  if (!target || !*target) return S_OK;  // 跳过这个条目
  RustOutStream *spec = new RustOutStream();
  spec->cb = this;
  CMyComPtr<ISequentialOutStream> stream(spec);
  out = stream;
  *outStream = out;
  (*outStream)->AddRef();
  return S_OK;
}

Z7_COM7F_IMF(ExtractCb::PrepareOperation(Int32)) { return S_OK; }
Z7_COM7F_IMF(ExtractCb::SetOperationResult(Int32)) { return S_OK; }
Z7_COM7F_IMF(ExtractCb::CryptoGetTextPassword(BSTR *out_pw)) {
  if (!out_pw) return E_INVALIDARG;
  if (!has_pw) return E_ABORT;
  return StringToBstr(pw, out_pw);
}

struct Item {
  UString path;
  bool is_dir = false;
  UInt64 size = 0;
};

struct Handle {
  CMyComPtr<IInArchive> archive;
  CMyComPtr<IInStream> stream;
  CMyComPtr<ICompressCodecsInfo> codecs_info;
  std::vector<Item> items;
};

}  // namespace

extern "C" {

// 打开档案；成功返回句柄，失败返回 nullptr 并把原因写进 err
void *lz_open(const char *path, const char *password, char *err, int err_cap) {
  Module &m = module();
  if (!m.create_object) {
    if (err && err_cap > 0) snprintf(err, (size_t)err_cap, "找不到 lib7z.so");
    return nullptr;
  }
  auto *h = new Handle();

  CInFileStream *fs = new CInFileStream();
  if (!fs->Open(path)) {
    delete fs;
    delete h;
    if (err && err_cap > 0) snprintf(err, (size_t)err_cap, "打不开文件");
    return nullptr;
  }
  h->stream = fs;

  CodecsInfo *codecs_spec = new CodecsInfo();
  codecs_spec->m = &m;
  CMyComPtr<ICompressCodecsInfo> codecs;
  codecs = (ICompressCodecsInfo *)codecs_spec;
  h->codecs_info = codecs;

  OpenCb *ocb_spec = new OpenCb();
  CMyComPtr<IArchiveOpenCallback> ocb(ocb_spec);
  if (password && *password) {
    ocb_spec->has_pw = true;
    ocb_spec->pw = UString(password);
  }

  UInt32 nf = 0;
  m.num_formats(&nf);
  for (UInt32 i = 0; i < nf && !h->archive; i++) {
    NCOM::CPropVariant cls;
    if (m.handler_prop(i, NArchive::NHandlerPropID::kClassID, &cls) != S_OK) continue;
    if (cls.vt != VT_BSTR) continue;
    CMyComPtr<IInArchive> a;
    if (m.create_object((const GUID *)cls.bstrVal, &IID_IInArchive, (void **)&a) != S_OK || !a)
      continue;
    // 注入编解码器（handler 是"外部 codecs"编译的，必须给它提供者）
    CMyComPtr<ISetCompressCodecsInfo> set_info;
    if (a.QueryInterface(IID_ISetCompressCodecsInfo, (void **)&set_info) == S_OK && set_info) {
      set_info->SetCompressCodecsInfo(codecs);
    }
    const UInt64 scan = (UInt64)1 << 23;
    if (a->Open(h->stream, &scan, ocb) == S_OK) h->archive = a;
  }
  if (!h->archive) {
    delete h;
    if (err && err_cap > 0) snprintf(err, (size_t)err_cap, "没有 handler 能打开（格式不支持或口令错误）");
    return nullptr;
  }

  UInt32 cnt = 0;
  h->archive->GetNumberOfItems(&cnt);
  h->items.resize(cnt);
  for (UInt32 i = 0; i < cnt; i++) {
    Item &it = h->items[i];
    NCOM::CPropVariant p;
    if (h->archive->GetProperty(i, kpidPath, &p) == S_OK && p.vt == VT_BSTR) it.path = p.bstrVal;
    p.Clear();
    if (h->archive->GetProperty(i, kpidIsDir, &p) == S_OK && p.vt == VT_BOOL)
      it.is_dir = (p.boolVal != VARIANT_FALSE);
    p.Clear();
    if (h->archive->GetProperty(i, kpidSize, &p) == S_OK && p.vt == VT_UI8)
      it.size = p.uhVal.QuadPart;
    p.Clear();
  }
  return h;
}

unsigned lz_count(void *h) { return h ? (unsigned)((Handle *)h)->items.size() : 0; }

int lz_item_path(void *h, unsigned i, char *buf, int cap) {
  auto *hd = (Handle *)h;
  if (!hd || i >= hd->items.size()) return -1;
  AString a;
  ConvertUnicodeToUTF8(hd->items[i].path, a);
  const int need = (int)a.Len();
  if (buf && cap > need) {
    memcpy(buf, a.Ptr(), (size_t)need);
    buf[need] = 0;
  }
  return need;
}

int lz_item_is_dir(void *h, unsigned i) {
  auto *hd = (Handle *)h;
  return (hd && i < hd->items.size() && hd->items[i].is_dir) ? 1 : 0;
}

unsigned long long lz_item_size(void *h, unsigned i) {
  auto *hd = (Handle *)h;
  return (hd && i < hd->items.size()) ? hd->items[i].size : 0;
}

// 解压：pick_path 给出目标（空＝跳过），on_data 负责写盘。
// 返回：0 成功，非 0 失败（err 里带原因）
int lz_extract(void *h,
               char *(*pick_path)(void *, unsigned),
               unsigned (*on_data)(void *, unsigned, const void *, unsigned),
               void *user,
               const char *password,
               char *err,
               int err_cap) {
  auto *hd = (Handle *)h;
  if (!hd || !hd->archive) return -1;
  ExtractCb *spec = new ExtractCb();
  CMyComPtr<IArchiveExtractCallback> cb(spec);
  spec->archive = hd->archive;
  spec->pick_path = pick_path;
  spec->on_data = on_data;
  spec->user = user;
  if (password && *password) {
    spec->has_pw = true;
    spec->pw = UString(password);
  }
  const UInt32 n = (UInt32)hd->items.size();
  HRESULT hr = hd->archive->Extract(nullptr, n, 0, cb);  // nullptr = 全部条目
  spec->out.Release();
  if (hr != S_OK) {
    if (err && err_cap > 0) snprintf(err, (size_t)err_cap, "解压失败 hr=0x%08x", (unsigned)hr);
    return 1;
  }
  return 0;
}

void lz_close(void *h) {
  auto *hd = (Handle *)h;
  if (!hd) return;
  if (hd->archive) hd->archive->Close();
  delete hd;
}

}  // extern "C"
