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

#ifndef LZ_WITH_7ZIP_MODULE
#include "CPP/Common/MyInitGuid.h"
#endif
#include "CPP/Common/MyWindows.h"
#include "CPP/Windows/PropVariant.h"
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

// 与 7-Zip 编在同一模块内：直接调用它导出的 C 函数（ArchiveExports / CodecExports）
extern "C" {
HRESULT CreateObject(const GUID *clsid, const GUID *iid, void **out);
HRESULT GetNumberOfFormats(UInt32 *numFormats);
HRESULT GetHandlerProperty2(UInt32 index, PROPID propID, PROPVARIANT *value);
HRESULT GetNumberOfMethods(UInt32 *numMethods);
HRESULT GetMethodProperty(UInt32 index, PROPID propID, PROPVARIANT *value);
HRESULT CreateDecoder(UInt32 index, const GUID *iid, void **coder);
HRESULT CreateEncoder(UInt32 index, const GUID *iid, void **coder);
}

// ---- 把 lib7z.so 的编解码器包成 ICompressCodecsInfo ---------------------
class CodecsInfo Z7_final : public ICompressCodecsInfo, public CMyUnknownImp {
  Z7_IFACES_IMP_UNK_1(ICompressCodecsInfo)
 public:
};

Z7_COM7F_IMF(CodecsInfo::GetNumMethods(UInt32 *numMethods)) {
  if (!numMethods) return E_INVALIDARG;
  *numMethods = 0;
  return GetNumberOfMethods(numMethods);
}

Z7_COM7F_IMF(CodecsInfo::GetProperty(UInt32 index, PROPID propID, PROPVARIANT *value)) {
  if (!value) return E_INVALIDARG;
  HRESULT hr = GetMethodProperty(index, propID, value);
  if (getenv("LNZIP_DEBUG") && propID == 2 /*kID*/)
    fprintf(stderr, "[lz] GetProperty(idx=%u, kID) -> 0x%08x\n", (unsigned)index, (unsigned)hr);
  return hr;
}

Z7_COM7F_IMF(CodecsInfo::CreateDecoder(UInt32 index, const GUID *iid, void **coder)) {
  if (!coder) return E_INVALIDARG;
  *coder = nullptr;
  HRESULT hr = CreateDecoder(index, iid, coder);
  if (getenv("LNZIP_DEBUG"))
    fprintf(stderr, "[lz] CreateDecoder(idx=%u) -> 0x%08x ptr=%p\n", (unsigned)index, (unsigned)hr,
            *coder);
  return hr;
}

Z7_COM7F_IMF(CodecsInfo::CreateEncoder(UInt32 index, const GUID *iid, void **coder)) {
  if (!coder) return E_INVALIDARG;
  *coder = nullptr;
  return CreateEncoder(index, iid, coder);
}

// ---- 打开回调（含口令）--------------------------------------------------

// 口令从 Rust 侧传来是 **UTF-8**。7-Zip 的 UString(const char*) 是逐字节转 wchar
// （Latin-1 语义），中文口令会被拆成多字符 → 口令永远不对（用户实测：
// 口令"唯ai雪莉酒"系统解压能开，我们一直报密码错误）。
static UString PwFromUtf8(const char *password) {
  AString a(password);     // AString 支持从 const char* 构造（逐字节，UTF-8 原样保留）
  UString u;
  if (!ConvertUTF8ToUnicode(a, u)) {
    u = UString();          // 非法 UTF-8：退回空（让 7-Zip 报需要口令）
  }
  return u;
}

class OpenCb Z7_final : public IArchiveOpenCallback,
                        public ICryptoGetTextPassword,
                        public CMyUnknownImp {
  Z7_IFACES_IMP_UNK_2(IArchiveOpenCallback, ICryptoGetTextPassword)
 public:
  bool has_pw = false;
  bool pw_asked = false;   // handler 索要过口令（= 头部加密）
  UString pw;
};

Z7_COM7F_IMF(OpenCb::SetTotal(const UInt64 *, const UInt64 *)) { return S_OK; }
Z7_COM7F_IMF(OpenCb::SetCompleted(const UInt64 *, const UInt64 *)) { return S_OK; }
Z7_COM7F_IMF(OpenCb::CryptoGetTextPassword(BSTR *out)) {
  if (!out) return E_INVALIDARG;
  if (!has_pw) {
    // 关键：这是"档案头部加密"的确证信号——7-Zip 在 Open 阶段就要口令。
    pw_asked = true;
    return E_ABORT;
  }
  pw_asked = true;
  return StringToBstr(pw, out);
}

// ---- 分卷（.001/.002/...）：把多个卷拼成一个连续 IInStream --------------
//
// 7-Zip CLI 遇到 .7z.001 时由 Split handler + IArchiveOpenVolumeCallback 拼流；
// 我们没有该回调，于是此前任何 .001 分卷都打不开（报告"格式不支持或文件损坏"）。
// 这里直接在打开阶段按 .001/.002/… 拼出等效的连续流，再交给普通 handler 解析。
class CVolumeStream Z7_final : public IInStream, public IStreamGetSize, public CMyUnknownImp {
  Z7_IFACES_IMP_UNK_3(IInStream, ISequentialInStream, IStreamGetSize)
 public:
  struct Vol {
    CMyComPtr<IInStream> stream;
    UInt64 start;
    UInt64 size;
  };
  std::vector<Vol> vols;
  UInt64 total = 0;
  UInt64 pos = 0;

  bool Add(const std::string &path) {
    CInFileStream *f = new CInFileStream();
    if (!f->Open(path.c_str())) {
      delete f;
      return false;
    }
    CMyComPtr<IInStream> s = f;
    UInt64 sz = 0;
    if (s->Seek(0, STREAM_SEEK_END, &sz) != S_OK || s->Seek(0, STREAM_SEEK_SET, nullptr) != S_OK)
      return false;
    vols.push_back(Vol{s, total, sz});
    total += sz;
    return true;
  }
  size_t Count() const { return vols.size(); }
};

Z7_COM7F_IMF(CVolumeStream::Read(void *data, UInt32 size, UInt32 *processedSize)) {
  if (processedSize) *processedSize = 0;
  if (size == 0 || pos >= total) return S_OK;
  UInt32 done = 0;
  Byte *out = (Byte *)data;
  while (done < size && pos < total) {
    size_t vi = 0;
    while (vi + 1 < vols.size() && pos >= vols[vi].start + vols[vi].size) vi++;
    const Vol &v = vols[vi];
    UInt64 local = pos - v.start;
    if (local >= v.size) break;
    UInt32 want = size - done;
    UInt64 remain = v.size - local;
    if ((UInt64)want > remain) want = (UInt32)remain;
    if (v.stream->Seek((Int64)local, STREAM_SEEK_SET, nullptr) != S_OK) break;
    UInt32 got = 0;
    HRESULT hr = v.stream->Read(out + done, want, &got);
    done += got;
    pos += got;
    if (hr != S_OK || got == 0) break;
  }
  if (processedSize) *processedSize = done;
  return S_OK;
}

Z7_COM7F_IMF(CVolumeStream::Seek(Int64 offset, UInt32 seekOrigin, UInt64 *newPosition)) {
  Int64 base = 0;
  if (seekOrigin == STREAM_SEEK_SET) base = 0;
  else if (seekOrigin == STREAM_SEEK_CUR) base = (Int64)pos;
  else if (seekOrigin == STREAM_SEEK_END) base = (Int64)total;
  else return STG_E_INVALIDFUNCTION;
  Int64 np = base + offset;
  if (np < 0) return STG_E_INVALIDFUNCTION;
  if ((UInt64)np > total) np = (Int64)total;
  pos = (UInt64)np;
  if (newPosition) *newPosition = pos;
  return S_OK;
}

Z7_COM7F_IMF(CVolumeStream::GetSize(UInt64 *size)) {
  if (!size) return E_INVALIDARG;
  *size = total;
  return S_OK;
}

// 路径最后一段是 .001 / .002… 这种纯数字后缀时，返回去掉后缀的前缀
static bool SplitBaseName(const char *path, std::string &base) {
  std::string p(path);
  const size_t slash = p.find_last_of('/');
  const size_t dot = p.find_last_of('.');
  if (dot == std::string::npos || (slash != std::string::npos && dot < slash)) return false;
  const std::string ext = p.substr(dot + 1);
  if (ext.size() < 3) return false;
  for (size_t i = 0; i < ext.size(); i++) {
    if (ext[i] < '0' || ext[i] > '9') return false;
  }
  base = p.substr(0, dot);
  return true;
}

// ---- 解压回调：GetStream 决定落盘路径 -----------------------------------
class ExtractCb Z7_final : public IArchiveExtractCallback,
                           public ICryptoGetTextPassword,
                           public CMyUnknownImp {
  Z7_IFACES_IMP_UNK_2(IArchiveExtractCallback, ICryptoGetTextPassword)
  Z7_IFACE_COM7_IMP(IProgress)
 public:
  CMyComPtr<IInArchive> archive;
  CMyComPtr<ISequentialOutStream> out;
  CMyComPtr<IOutStream> out_file;
  // Rust 侧回调：给出条目 index → 目标路径（UTF-8），空串表示跳过
  char *(*pick_path)(void *user, unsigned index) = nullptr;
  unsigned (*on_data)(void *user, unsigned index, const void *data, unsigned len) = nullptr;
  void (*on_done)(void *user, unsigned index) = nullptr;
  void *user = nullptr;
  unsigned current = 0;

  bool has_pw = false;
  UString pw;
  bool canceled = false;
  unsigned num_errors = 0;     // SetOperationResult != kOK 的条目数
  int first_error = 0;         // 第一个错误的 NOperationResult
  unsigned long long written = 0;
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
  if (ok) cb->written += size;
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
  spec->index = index;   // 缺这一行：所有条目都按 0 号写盘（一开始就踩了）
  CMyComPtr<ISequentialOutStream> stream(spec);
  out = stream;
  *outStream = out;
  (*outStream)->AddRef();
  return S_OK;
}

Z7_COM7F_IMF(ExtractCb::PrepareOperation(Int32)) { return S_OK; }
Z7_COM7F_IMF(ExtractCb::SetOperationResult(Int32 op_res)) {
  // 逐条目结果：非 kOK 说明这条失败（CRC/数据错误/方法不支持…），必须上报；
  // kOK 则通知上层"这条写完了"（零字节文件也要在这里落地）。
  if (op_res != NArchive::NExtract::NOperationResult::kOK) {
    if (num_errors == 0) first_error = (int)op_res;
    num_errors++;
  } else if (on_done) {
    on_done(user, current);
  }
  return S_OK;
}
Z7_COM7F_IMF(ExtractCb::CryptoGetTextPassword(BSTR *out_pw)) {
  if (!out_pw) return E_INVALIDARG;
  if (!has_pw) return E_ABORT;
  return StringToBstr(pw, out_pw);
}

struct Item {
  UString path;
  bool is_dir = false;
  UInt64 size = 0;
  UString symlink;   // 非空 = 该条目是符号链接，内容是目标路径
  UInt64 mtime = 0;  // FILETIME（100ns since 1601）
  UInt32 crc = 0;
  UInt64 pack_size = 0;
  UInt32 attrib = 0;
  UInt32 posix_attrib = 0;
  bool encrypted = false;
};

struct Handle {
  CMyComPtr<IInArchive> archive;
  CMyComPtr<IInStream> stream;
  CMyComPtr<ICompressCodecsInfo> codecs_info;
  std::vector<Item> items;
  bool encrypted = false;   // 档案级 kpidEncrypted（含"任一条目加密"）
};

}  // namespace

extern "C" {

// 打开档案；成功返回句柄，失败返回 nullptr 并把原因写进 err
void *lz_open(const char *path, const char *password, char *err, int err_cap, int *out_pw_needed) {
  auto *h = new Handle();

  // 分卷：path 形如 *.001 时先按 .001/.002/… 拼成连续流；不足两卷则当普通文件
  {
    std::string base;
    if (SplitBaseName(path, base)) {
      CVolumeStream *spec = new CVolumeStream();
      for (int i = 1; i <= 999; i++) {
        char ext[16];
        snprintf(ext, sizeof(ext), ".%03d", i);
        if (!spec->Add(base + ext)) break;
      }
      if (spec->Count() >= 2) {
        h->stream = spec;   // CMyComPtr 接管引用
      } else {
        delete spec;
      }
    }
  }
  if (!h->stream) {
    CInFileStream *fs = new CInFileStream();
    if (!fs->Open(path)) {
      delete fs;
      delete h;
      if (err && err_cap > 0) snprintf(err, (size_t)err_cap, "打不开文件");
      return nullptr;
    }
    h->stream = fs;
  }

  CodecsInfo *codecs_spec = new CodecsInfo();
  CMyComPtr<ICompressCodecsInfo> codecs;
  codecs = (ICompressCodecsInfo *)codecs_spec;
  h->codecs_info = codecs;

  OpenCb *ocb_spec = new OpenCb();
  CMyComPtr<IArchiveOpenCallback> ocb(ocb_spec);
  if (password && *password) {
    ocb_spec->has_pw = true;
    ocb_spec->pw = PwFromUtf8(password);
  }

  UInt32 nf = 0;
  GetNumberOfFormats(&nf);
  const bool dbg = getenv("LNZIP_DEBUG") != nullptr;
  if (dbg) {
    UInt32 nm = 0;
    GetNumberOfMethods(&nm);
    fprintf(stderr, "[lz] formats=%u methods=%u\n", (unsigned)nf, (unsigned)nm);
  }
  for (UInt32 i = 0; i < nf && !h->archive; i++) {
    NCOM::CPropVariant cls;
    if (GetHandlerProperty2(i, NArchive::NHandlerPropID::kClassID, &cls) != S_OK) continue;
    if (cls.vt != VT_BSTR) continue;
    CMyComPtr<IInArchive> a;
    HRESULT hr_create = CreateObject((const GUID *)cls.bstrVal, &IID_IInArchive, (void **)&a);
    if (dbg) {
      NCOM::CPropVariant nm2;
      GetHandlerProperty2(i, NArchive::NHandlerPropID::kName, &nm2);
      AString an;
      if (nm2.vt == VT_BSTR) ConvertUnicodeToUTF8(UString(nm2.bstrVal), an);
      fprintf(stderr, "[lz] handler[%u]=%s create=0x%08x\n", (unsigned)i, an.Ptr(), (unsigned)hr_create);
    }
    if (hr_create != S_OK || !a) continue;
    // 注入编解码器（handler 是"外部 codecs"编译的，必须给它提供者）
    CMyComPtr<ISetCompressCodecsInfo> set_info;
    HRESULT hr_qi = a.QueryInterface(IID_ISetCompressCodecsInfo, (void **)&set_info);
    HRESULT hr_set = E_FAIL;
    if (hr_qi == S_OK && set_info) hr_set = set_info->SetCompressCodecsInfo(codecs);
    // 每个 handler 试开之前必须把流位置复位：上一个 handler 可能已读到 EOF
    // （7-Zip 自己的 OpenArchive 也是这么做的）。少了这一句，除首个 handler 外
    // 全部拿到 EOF 的流 → 统统返回 S_FALSE。
    h->stream->Seek(0, STREAM_SEEK_SET, nullptr);
    const UInt64 scan = (UInt64)1 << 23;
    HRESULT hr_open = a->Open(h->stream, &scan, ocb);
    if (dbg)
      fprintf(stderr, "[lz]   qi=0x%08x set=0x%08x open=0x%08x\n", (unsigned)hr_qi, (unsigned)hr_set,
              (unsigned)hr_open);
    if (hr_open == S_OK) h->archive = a;
  }
  if (out_pw_needed) *out_pw_needed = ocb_spec->pw_asked ? 1 : 0;
  if (!h->archive) {
    delete h;
    if (err && err_cap > 0) {
      if (ocb_spec->pw_asked)
        snprintf(err, (size_t)err_cap, "需要口令（该档案头部加密）");
      else
        snprintf(err, (size_t)err_cap, "没有 handler 能打开（格式不支持或文件损坏）");
    }
    return nullptr;
  }

  if (getenv("LNZIP_DEBUG")) fprintf(stderr, "[lz] opened, enumerating\n");
  UInt32 cnt = 0;
  h->archive->GetNumberOfItems(&cnt);
  if (getenv("LNZIP_DEBUG")) fprintf(stderr, "[lz] items=%u\n", (unsigned)cnt);
  h->items.resize(cnt);
  for (UInt32 i = 0; i < cnt; i++) {
    const bool d2 = getenv("LNZIP_DEBUG") != nullptr;
    if (d2 && i < 3) { fprintf(stderr, "[lz] item %u: path...", (unsigned)i); fflush(stderr); }
    Item &it = h->items[i];
    NCOM::CPropVariant p;
    HRESULT hp = h->archive->GetProperty(i, kpidPath, &p);
    if (d2 && i < 3) { fprintf(stderr, "hr=0x%08x vt=%u\n", (unsigned)hp, (unsigned)p.vt); fflush(stderr); }
    if (hp == S_OK && p.vt == VT_BSTR) it.path = p.bstrVal;
    p.Clear();
    if (d2) { fprintf(stderr, "  isdir..."); fflush(stderr); }
    HRESULT hi = h->archive->GetProperty(i, kpidIsDir, &p);
    if (d2) { fprintf(stderr, "hr=0x%08x vt=%u\n", (unsigned)hi, (unsigned)p.vt); fflush(stderr); }
    if (hi == S_OK && p.vt == VT_BOOL) it.is_dir = (p.boolVal != VARIANT_FALSE);
    p.Clear();
    if (d2) { fprintf(stderr, "  size..."); fflush(stderr); }
    HRESULT hs = h->archive->GetProperty(i, kpidSize, &p);
    if (d2) { fprintf(stderr, "hr=0x%08x vt=%u\n", (unsigned)hs, (unsigned)p.vt); fflush(stderr); }
    if (hs == S_OK && p.vt == VT_UI8) it.size = p.uhVal.QuadPart;
    // 元数据：时间 / CRC / 压缩后大小 / 属性（列表显示用）
    p.Clear();
    if (h->archive->GetProperty(i, kpidMTime, &p) == S_OK && p.vt == VT_FILETIME)
      it.mtime = ((UInt64)p.filetime.dwHighDateTime << 32) | p.filetime.dwLowDateTime;
    p.Clear();
    if (h->archive->GetProperty(i, kpidCRC, &p) == S_OK && p.vt == VT_UI4) it.crc = p.ulVal;
    p.Clear();
    if (h->archive->GetProperty(i, kpidPackSize, &p) == S_OK && p.vt == VT_UI8)
      it.pack_size = p.uhVal.QuadPart;
    p.Clear();
    if (h->archive->GetProperty(i, kpidAttrib, &p) == S_OK && p.vt == VT_UI4) it.attrib = p.ulVal;
    p.Clear();
    if (h->archive->GetProperty(i, kpidPosixAttrib, &p) == S_OK && p.vt == VT_UI4)
      it.posix_attrib = p.ulVal;
    p.Clear();
    if (h->archive->GetProperty(i, kpidEncrypted, &p) == S_OK && p.vt == VT_BOOL)
      it.encrypted = (p.boolVal != VARIANT_FALSE);
    if (d2) { fprintf(stderr, "  clear..."); fflush(stderr); }
    p.Clear();
    if (d2) { fprintf(stderr, "ok\n"); fflush(stderr); }
  }
  {
    NCOM::CPropVariant ap;
    if (h->archive->GetArchiveProperty(kpidEncrypted, &ap) == S_OK && ap.vt == VT_BOOL)
      h->encrypted = (ap.boolVal != VARIANT_FALSE);
    if (!h->encrypted) {
      for (const auto &it : h->items)
        if (it.encrypted) { h->encrypted = true; break; }
    }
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

unsigned long long lz_item_mtime(void *h, unsigned i) {
  auto *hd = (Handle *)h;
  return (hd && i < hd->items.size()) ? hd->items[i].mtime : 0;
}

unsigned lz_item_crc(void *h, unsigned i) {
  auto *hd = (Handle *)h;
  return (hd && i < hd->items.size()) ? hd->items[i].crc : 0;
}

unsigned long long lz_item_packsize(void *h, unsigned i) {
  auto *hd = (Handle *)h;
  return (hd && i < hd->items.size()) ? hd->items[i].pack_size : 0;
}

unsigned lz_item_posix_attrib(void *h, unsigned i) {
  auto *hd = (Handle *)h;
  return (hd && i < hd->items.size()) ? hd->items[i].posix_attrib : 0;
}

unsigned lz_item_attrib(void *h, unsigned i) {
  auto *hd = (Handle *)h;
  return (hd && i < hd->items.size()) ? hd->items[i].attrib : 0;
}

int lz_item_symlink(void *h, unsigned i, char *buf, int cap) {
  auto *hd = (Handle *)h;
  if (!hd || i >= hd->items.size() || hd->items[i].symlink.IsEmpty()) return -1;
  AString a;
  ConvertUnicodeToUTF8(hd->items[i].symlink, a);
  const int need = (int)a.Len();
  if (buf && cap > need) {
    memcpy(buf, a.Ptr(), (size_t)need);
    buf[need] = 0;
  }
  return need;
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
               void (*on_done)(void *, unsigned),
               void *user,
               const char *password,
               char *err,
               int err_cap,
               unsigned *out_errors,
               int *out_first_error,
               unsigned long long *out_written) {
  auto *hd = (Handle *)h;
  if (!hd || !hd->archive) return -1;
  ExtractCb *spec = new ExtractCb();
  CMyComPtr<IArchiveExtractCallback> cb(spec);
  spec->archive = hd->archive;
  spec->pick_path = pick_path;
  spec->on_data = on_data;
  spec->on_done = on_done;
  spec->user = user;
  if (password && *password) {
    spec->has_pw = true;
    spec->pw = PwFromUtf8(password);
  }
  const UInt32 n = (UInt32)hd->items.size();
  // 7-Zip 要求显式的索引数组（传 nullptr 未定义）
  std::vector<UInt32> indices(n);
  for (UInt32 i = 0; i < n; i++) indices[i] = i;
  HRESULT hr = hd->archive->Extract(indices.data(), n, 0, cb);
  spec->out.Release();
  if (out_errors) *out_errors = spec->num_errors;
  if (out_first_error) *out_first_error = spec->first_error;
  if (out_written) *out_written = spec->written;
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

// ---------------------------------------------------------------------------
// 口令探测：testMode 解压单个条目，数据全部丢弃，不碰文件系统。
// ---------------------------------------------------------------------------
class DiscardStream Z7_final : public IOutStream, public CMyUnknownImp {
  Z7_IFACES_IMP_UNK_2(ISequentialOutStream, IOutStream)
 public:
  DiscardStream() {}
};

Z7_COM7F_IMF(DiscardStream::SetSize(UInt64)) { return S_OK; }
Z7_COM7F_IMF(DiscardStream::Seek(Int64, UInt32, UInt64 *newPos)) {
  if (newPos) *newPos = 0;
  return S_OK;
}
Z7_COM7F_IMF(DiscardStream::Write(const void *, UInt32 size, UInt32 *processed)) {
  if (processed) *processed = size;
  return S_OK;
}

class TestCb Z7_final : public IArchiveExtractCallback,
                        public ICryptoGetTextPassword,
                        public CMyUnknownImp {
  Z7_IFACES_IMP_UNK_2(IArchiveExtractCallback, ICryptoGetTextPassword)
  Z7_IFACE_COM7_IMP(IProgress)
 public:
  bool has_pw = false;
  UString pw;
  int first_error = 0;
  TestCb() {}
};

Z7_COM7F_IMF(TestCb::SetTotal(UInt64)) { return S_OK; }
Z7_COM7F_IMF(TestCb::SetCompleted(const UInt64 *)) { return S_OK; }
Z7_COM7F_IMF(TestCb::GetStream(UInt32, ISequentialOutStream **outStream, Int32 askExtractMode)) {
  *outStream = nullptr;
  if (askExtractMode != NArchive::NExtract::NAskMode::kExtract) return S_OK;
  DiscardStream *ds = new DiscardStream();
  CMyComPtr<ISequentialOutStream> st(ds);
  *outStream = st.Detach();
  return S_OK;
}
Z7_COM7F_IMF(TestCb::PrepareOperation(Int32)) { return S_OK; }
Z7_COM7F_IMF(TestCb::SetOperationResult(Int32 r)) {
  if (r != NArchive::NExtract::NOperationResult::kOK && first_error == 0) first_error = (int)r;
  return S_OK;
}
Z7_COM7F_IMF(TestCb::CryptoGetTextPassword(BSTR *password)) {
  if (!has_pw) return E_ABORT;   // 没口令：让 7-Zip 立刻停下，别落盘
  *password = SysAllocString(pw);
  return *password ? S_OK : E_OUTOFMEMORY;
}

// 返回：0 = 口令可用（或不需要）；1 = 需要口令；2 = 其他错误
extern "C" int lz_item_encrypted(void *h, unsigned i) {
  auto *hd = (Handle *)h;
  return (hd && i < hd->items.size() && hd->items[i].encrypted) ? 1 : 0;
}

extern "C" int lz_archive_encrypted(void *h) {
  auto *hd = (Handle *)h;
  return (hd && hd->encrypted) ? 1 : 0;
}

extern "C" int lz_test_one(void *h, unsigned index, const char *password, char *err, int err_cap) {
  auto *hd = (Handle *)h;
  if (err && err_cap > 0) err[0] = 0;
  if (!hd || index >= hd->items.size()) return 2;
  TestCb *cb = new TestCb();
  CMyComPtr<IArchiveExtractCallback> ec(cb);
  if (password && *password) {
    cb->has_pw = true;
    cb->pw = PwFromUtf8(password);   // 与 lz_open / lz_extract 一致
  }
  UInt32 idx = index;
  HRESULT hr = hd->archive->Extract(&idx, 1, 1 /* testMode */, ec);
  const int first_error = cb->first_error;
  const bool had_pw = cb->has_pw;
  ec.Release();
  if (hr != S_OK) {
    if (hr == E_ABORT) return 1;
    if (err && err_cap > 0) snprintf(err, err_cap, "hr=%08x", (unsigned)hr);
    return 2;
  }
  if (first_error == NArchive::NExtract::NOperationResult::kWrongPassword) return 1;
  if (first_error == NArchive::NExtract::NOperationResult::kDataError && !had_pw) return 1;
  if (first_error != 0) return 2;
  return 0;
}
