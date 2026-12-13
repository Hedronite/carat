// carat_extract.cpp: single-pass Clang 23 AST + PPCallbacks + LLVM IR extractor
// Emits carat.facts/1 JSON per translation unit. Never decides rules or policy.

#include "clang/AST/ASTConsumer.h"
#include "clang/AST/ASTContext.h"
#include "clang/AST/Attr.h"
#include "clang/AST/Decl.h"
#include "clang/AST/Expr.h"
#include "clang/AST/PrettyPrinter.h"
#include "clang/AST/RecordLayout.h"
#include "clang/AST/RecursiveASTVisitor.h"
#include "clang/AST/Stmt.h"
#include "clang/Basic/Diagnostic.h"
#include "clang/Basic/FileManager.h"
#include "clang/Basic/SourceManager.h"
#include "clang/Basic/Version.h"
#include "clang/Frontend/CompilerInstance.h"
#include "clang/Frontend/FrontendOptions.h"
#include "clang/Frontend/FrontendPluginRegistry.h"
#include "clang/Lex/Lexer.h"
#include "clang/Lex/MacroArgs.h"
#include "clang/Lex/MacroInfo.h"
#include "clang/Lex/PPCallbacks.h"
#include "clang/Lex/Preprocessor.h"
#include "llvm/IR/Constants.h"
#include "llvm/IR/Function.h"
#include "llvm/IR/GlobalVariable.h"
#include "llvm/IR/InlineAsm.h"
#include "llvm/IR/Instructions.h"
#include "llvm/IR/IntrinsicInst.h"
#include "llvm/IR/Module.h"
#include "llvm/IR/PassManager.h"
#include "llvm/Passes/PassBuilder.h"
#include "llvm/Plugins/PassPlugin.h"
#include "llvm/Support/JSON.h"
#include "llvm/Support/Path.h"
#include "llvm/Support/raw_ostream.h"
#include "llvm/Support/SHA256.h"

#include <algorithm>
#include <cctype>
#include <cstdlib>
#include <filesystem>
#include <fstream>
#include <cstdio>
#include <map>
#include <optional>
#include <regex>
#include <unordered_map>
#include <set>
#include <sstream>
#include <string>
#include <vector>

namespace fs = std::filesystem;
using namespace clang;

namespace {

// ---- Shared per-TU state between Clang frontend & LLVM pass ----
struct TypeRef {
  std::string written;
  std::string canonical;
  bool is_pointer = false;
  bool is_const = false;
  bool is_volatile = false;
  std::string record_id;   // empty => null
  std::string enum_id;     // empty => null
  bool pointee_const = false;
};

struct CallbackArgFact {
  std::string fn;
  TypeRef fn_param_type;
  TypeRef ctx_arg_type;
};

struct CallSiteFact {
  std::string callee;
  unsigned line = 0;
  bool in_loop = false;
  int const_len = -1; // -1 => null, 0 => false, 1 => true
  bool size_arg_has_nonconst_mul = false;
  bool realloc_self_assign = false;
  std::vector<CallbackArgFact> callback_args;
};

struct ParamFact {
  std::string name;
  TypeRef type;
  std::string array_len;
};

struct AtomicOpFact {
  std::string op;
  std::string ordering;
  bool has_failure = false;
  std::string failure_ordering;
};
struct FnFact {
  std::string name;
  std::string key;
  std::string linkage = "external";
  bool defined = false;
  std::string file;
  std::vector<std::string> annotations;
  TypeRef return_type;
  std::vector<ParamFact> params;
  std::vector<CallSiteFact> ast_calls;
  std::set<std::string> ir_calls;
  std::set<std::string> fn_refs;
  std::vector<AtomicOpFact> atomic_ops;
  unsigned indirect_calls = 0;
  unsigned atomics = 0;
  unsigned trap_sites = 0;
  unsigned variable_copies = 0;
  unsigned inline_asm = 0;
  unsigned dyn_stack_allocs = 0;
  unsigned complexity = 1;
  bool has_body_range = false;
  std::string body_file;
  unsigned body_start_line = 1;
  unsigned body_start_col = 1;
  unsigned body_end_line = 1;
};

struct DeclFact {
  std::string name;
  std::string file;
  unsigned line = 0;
  std::string linkage = "external";
  TypeRef return_type;
  std::vector<TypeRef> params;
};

struct NodeKindFact {
  std::string kind;
  unsigned line = 0;
};

struct CastFact {
  std::string expr_kind;
  std::string cast_kind;
  TypeRef from;
  TypeRef to;
  unsigned line = 0;
  bool from_is_zero_literal = false;
};

struct MemberAccessFact {
  std::string field;
  std::string record_id;
  std::string record_name;
  TypeRef base_type;
  unsigned line = 0;
};

struct InitFact {
  std::string kind;
  TypeRef type;
  unsigned line = 0;
};

struct LocalVarFact {
  std::string name;
  std::string storage = "auto";
  TypeRef type;
  bool has_init = false;
  unsigned line = 0;
};

struct NullUseFact {
  unsigned line = 0;
  std::string file;
};

struct BodyFact {
  std::string fn;
  std::string file;
  std::vector<NodeKindFact> node_kinds;
  std::vector<CastFact> casts;
  std::vector<MemberAccessFact> member_accesses;
  std::vector<InitFact> inits;
  std::vector<LocalVarFact> local_vars;
  std::vector<NullUseFact> null_macro_uses;
};

struct FieldFact {
  std::string id;
  std::string name;
  TypeRef type;
  std::string array_len;
  bool is_private = false;
  unsigned line = 0;
  uint64_t offset_bytes = 0;
  std::optional<TypeRef> element_type;
};

struct RecordFact {
  std::string id;
  std::string name;
  std::set<std::string> typedef_names;
  std::string tag = "struct";
  bool is_anonymous = false;
  std::string decl_file;
  unsigned decl_line = 0;
  std::string enclosing_fn;
  uint64_t size_bytes = 0;
  uint64_t align_bytes = 0;
  uint64_t padding_bytes = 0;
  std::vector<FieldFact> fields;
};

struct EnumVariantFact {
  std::string name;
  int64_t value = 0;
};

struct EnumFact {
  std::string id;
  std::string name; // empty => null
  std::set<std::string> typedef_names;
  std::string decl_file;
  unsigned decl_line = 0;
  uint64_t size_bytes = 0;
  bool is_signed = false;
  TypeRef underlying_type;
  std::vector<EnumVariantFact> variants;
};

struct GlobalFact {
  std::string name;
  std::string file;
  unsigned line = 0;
  std::string linkage = "external";
  TypeRef type;
  bool has_init = false;
  std::set<std::string> fn_refs;
  std::vector<CastFact> casts;
  std::vector<InitFact> inits;
};

struct MacroFact {
  std::string name;
  std::string file;
  unsigned line = 1;
  bool is_function_like = false;
  std::vector<std::string> params;
  bool variadic = false;
  std::string body;
};

struct IncludeFact {
  std::string file;
  unsigned line = 1;
  std::string target;
  bool is_angled = false;
};

struct FtmFact {
  std::string name;
  std::string file;
  unsigned line = 1;
};

struct DatumItemFact {
  std::string key;
  std::string hash;
  std::string canonical;
};

struct ClaimLawFact {
  std::string name;
  std::string status;
  std::vector<TypeRef> params;
};

struct ClaimGenFact {
  std::string name;
  std::vector<TypeRef> params;
};

struct DiagFact {
  std::string severity;
  std::string message;
  std::string file;
  unsigned line = 0;
  std::string flag;
};

struct FactsState {
  std::string out_path;
  std::string input_file;
  std::string module_name;
  std::string header_file;
  std::string habit_hash;
  std::string clang_version;
  std::string llvm_version;
  std::vector<std::string> flags;

  std::map<std::string, FnFact> functions; // keyed by FnFact::key
  std::vector<DeclFact> declarations;
  std::vector<BodyFact> bodies;
  std::map<std::string, RecordFact> records; // keyed by id
  std::map<std::string, EnumFact> enums; // keyed by id
  std::map<std::string, GlobalFact> globals; // keyed by name
  std::vector<MacroFact> macros;
  std::vector<NullUseFact> all_null_uses;
  std::vector<IncludeFact> includes;
  std::vector<FtmFact> feature_test_macros;
  bool include_guard = true;
  unsigned header_conditionals = 0;

  std::string datum_hash;
  std::vector<DatumItemFact> datum_items;
  std::vector<ClaimLawFact> laws;
  std::vector<std::string> invariants;
  std::vector<ClaimGenFact> generators;
  std::vector<std::string> totals;
  std::string evidence_floor;
  std::vector<DiagFact> diagnostics;
  bool ast_done = false;
  bool ir_done = false;
  bool written = false;

  void reset() { *this = FactsState{}; }
};

static FactsState g_facts;

static std::unordered_map<const void *, unsigned> g_ptr_ids;
static unsigned g_next_ptr_id = 1;

static void reset_ptr_ids() {
  g_ptr_ids.clear();
  g_next_ptr_id = 1;
}

// ---- Helpers ----
static std::string sha256_hex16(const std::string &data) {
  auto digest = llvm::SHA256::hash(llvm::ArrayRef<uint8_t>(
      reinterpret_cast<const uint8_t *>(data.data()), data.size()));
  static const char hex[] = "0123456789abcdef";
  std::string out;
  out.reserve(16);
  for (size_t i = 0; i < 8; ++i) {
    out.push_back(hex[(digest[i] >> 4) & 0xF]);
    out.push_back(hex[digest[i] & 0xF]);
  }
  return out;
}

static std::string ptr_id(const void *p) {
  if (!p) return "";
  auto it = g_ptr_ids.find(p);
  if (it == g_ptr_ids.end())
    it = g_ptr_ids.emplace(p, g_next_ptr_id++).first;
  char buf[16];
  std::snprintf(buf, sizeof(buf), "0x%08x", it->second);
  return std::string(buf);
}

static std::optional<std::string> runtime_tree_rel(fs::path abs) {
  struct Root {
    const char *env;
    const char *prefix;
  };
  static const Root roots[] = {
      {"CARAT_INCLUDE_DIR", "include/"},
      {"CARAT_RUNTIME_DIR", "src/"},
  };
  std::error_code ec;
  abs = fs::weakly_canonical(abs, ec);
  if (ec) return std::nullopt;
  for (const Root &r : roots) {
    const char *env = std::getenv(r.env);
    if (!env || !*env) continue;
    fs::path root = fs::weakly_canonical(fs::path(env), ec);
    if (ec || root.empty()) continue;
    std::error_code rel_ec;
    auto tail = fs::relative(abs, root, rel_ec);
    if (rel_ec || tail.empty() || tail.native().rfind("..", 0) == 0) continue;
    return std::string(r.prefix) + tail.generic_string();
  }
  return std::nullopt;
}

static std::string norm_path(std::string p) {
  if (p.empty()) return p;
  std::error_code ec;
  auto cwd = fs::current_path(ec);
  if (!ec) {
    fs::path fp(p);
    if (fp.is_absolute()) {
      auto rel = fs::relative(fp, cwd, ec);
      if (!ec && !rel.empty() && rel.native().rfind("..", 0) != 0)
        p = rel.generic_string();
    }
  }
  if (!p.empty() && p[0] == '/') {
    if (auto rt = runtime_tree_rel(fs::path(p))) p = *rt;
  }
  if (p.rfind("./", 0) == 0) p = p.substr(2);
  return p;
}

static bool is_project_file(const std::string &f) {
  return !f.empty() && f[0] != '/';
}

// LLVM atomic orderings, spelled the way the facts schema spells them. The
// mapping is total: Unordered and Monotonic both mean "monotonic" to C.
static std::string ordering_name(llvm::AtomicOrdering o) {
  switch (o) {
  case llvm::AtomicOrdering::Unordered:
  case llvm::AtomicOrdering::Monotonic:
    return "monotonic";
  case llvm::AtomicOrdering::Acquire:
    return "acquire";
  case llvm::AtomicOrdering::Release:
    return "release";
  case llvm::AtomicOrdering::AcquireRelease:
    return "acq_rel";
  case llvm::AtomicOrdering::SequentiallyConsistent:
    return "seq_cst";
  case llvm::AtomicOrdering::NotAtomic:
    break;
  }
  // NotAtomic never reaches an atomic instruction; the fallback keeps the
  // enum total without inventing a sixth spelling.
  return "monotonic";
}

static std::string module_name_of(const std::string &file) {
  std::string base = fs::path(file).filename().string();
  if (base.size() > 2 && (base.substr(base.size() - 2) == ".c" || base.substr(base.size() - 2) == ".h"))
    base = base.substr(0, base.size() - 2);
  const std::string laws = "_laws";
  if (base.size() > laws.size() && base.substr(base.size() - laws.size()) == laws)
    base = base.substr(0, base.size() - laws.size());
  return base;
}

static std::vector<std::string> include_search_dirs(const std::string &file_dir) {
  std::vector<std::string> dirs;
  if (const char *env = std::getenv("CARAT_INCLUDE")) {
    std::string s(env);
    size_t start = 0;
    while (start <= s.size()) {
      size_t end = s.find(':', start);
      std::string part = s.substr(start, end == std::string::npos ? std::string::npos : end - start);
      if (!part.empty()) dirs.push_back(part);
      if (end == std::string::npos) break;
      start = end + 1;
    }
  }
  dirs.push_back("include");
  dirs.push_back("examples");
  if (!file_dir.empty()) dirs.push_back(file_dir);
  return dirs;
}

static std::string header_for(const std::string &file) {
  std::string stem = fs::path(file).stem().string() + ".h";
  std::string dir = fs::path(file).parent_path().string();
  for (const std::string &d : include_search_dirs(dir)) {
    if (d.empty()) continue;
    fs::path cand = fs::path(d) / stem;
    if (fs::exists(cand)) return norm_path(cand.generic_string());
  }
  return "";
}

static TypeRef make_type_ref(QualType qt, ASTContext &ctx) {
  TypeRef tr;
  if (qt.isNull()) return tr;
  PrintingPolicy pp(ctx.getLangOpts());
  pp.SuppressTagKeyword = false;
  tr.written = qt.getAsString(pp);
  QualType can = qt.getCanonicalType();
  tr.canonical = can.getAsString(pp);
  tr.is_pointer = can->isPointerType() || can->isFunctionPointerType();
  tr.is_const = qt.isConstQualified();
  tr.is_volatile = qt.isVolatileQualified();
  QualType pointee = can->isPointerType() ? can->getPointeeType() : can;
  tr.pointee_const = can->isPointerType() && can->getPointeeType().isConstQualified();
  if (const auto *rt = pointee->getAs<RecordType>()) {
    if (const auto *rd = rt->getDecl()) tr.record_id = ptr_id(rd->getCanonicalDecl());
  }
  if (const auto *et = pointee->getAs<EnumType>()) {
    if (const auto *ed = et->getDecl()) tr.enum_id = ptr_id(ed->getCanonicalDecl());
  }
  return tr;
}

static std::string collapse_ws(const std::string &s) {
  std::string out;
  out.reserve(s.size());
  bool in_ws = false;
  for (unsigned char c : s) {
    if (std::isspace(c)) {
      if (!in_ws && !out.empty()) {
        out.push_back(' ');
        in_ws = true;
      }
    } else {
      out.push_back(static_cast<char>(c));
      in_ws = false;
    }
  }
  if (!out.empty() && out.back() == ' ') out.pop_back();
  return out;
}

static bool has_ann(const FnFact &f, const std::string &exact) {
  return std::find(f.annotations.begin(), f.annotations.end(), exact) != f.annotations.end();
}

static std::string ann_value(const FnFact &f, const std::string &prefix) {
  for (const auto &a : f.annotations) {
    if (a.rfind(prefix, 0) == 0) return a.substr(prefix.size());
  }
  return "";
}

// ---- JSON emission ----
static llvm::json::Value type_to_json(const TypeRef &t) {
  llvm::json::Object o;
  o["written"] = t.written;
  o["canonical"] = t.canonical;
  o["is_pointer"] = t.is_pointer;
  o["is_const"] = t.is_const;
  o["is_volatile"] = t.is_volatile;
  o["pointee_const"] = t.pointee_const;
  if (t.record_id.empty()) o["record_id"] = nullptr;
  else o["record_id"] = t.record_id;
  if (t.enum_id.empty()) o["enum_id"] = nullptr;
  else o["enum_id"] = t.enum_id;
  return o;
}

static llvm::json::Value cast_to_json(const CastFact &c) {
  llvm::json::Object o;
  o["expr_kind"] = c.expr_kind;
  o["cast_kind"] = c.cast_kind;
  o["from"] = type_to_json(c.from);
  o["to"] = type_to_json(c.to);
  o["line"] = static_cast<int64_t>(c.line);
  o["from_is_zero_literal"] = c.from_is_zero_literal;
  return o;
}

static llvm::json::Value init_to_json(const InitFact &in) {
  llvm::json::Object o;
  o["kind"] = in.kind;
  o["type"] = type_to_json(in.type);
  o["line"] = static_cast<int64_t>(in.line);
  return o;
}

static void write_facts_json() {
  if (g_facts.written || g_facts.out_path.empty()) return;
  g_facts.written = true;

  llvm::json::Object root;
  root["schema"] = "carat.facts/1";
  root["module"] = g_facts.module_name;
  root["file"] = g_facts.input_file;
  if (g_facts.header_file.empty()) root["header"] = nullptr;
  else root["header"] = g_facts.header_file;
  root["habit_hash"] = g_facts.habit_hash.empty() ? std::string(16, '0') : g_facts.habit_hash;

  llvm::json::Object tc;
  tc["clang_version"] = g_facts.clang_version;
  tc["llvm_version"] = g_facts.llvm_version;
  tc["std"] = "c23";
  llvm::json::Array fl;
  for (const auto &s : g_facts.flags) fl.push_back(s);
  tc["flags"] = std::move(fl);
  root["toolchain"] = std::move(tc);

  // functions
  llvm::json::Array fns;
  for (const auto &[k, f] : g_facts.functions) {
    llvm::json::Object fo;
    fo["name"] = f.name;
    fo["key"] = f.key;
    fo["linkage"] = f.linkage;
    fo["defined"] = f.defined;
    fo["file"] = f.file;
    llvm::json::Array anns;
    for (const auto &a : f.annotations) anns.push_back(a);
    fo["annotations"] = std::move(anns);
    fo["return_type"] = type_to_json(f.return_type);
    llvm::json::Array ps;
    for (const auto &p : f.params) {
      llvm::json::Object po;
      po["name"] = p.name;
      po["type"] = type_to_json(p.type);
      if (p.array_len.empty()) po["array_len"] = nullptr;
      else po["array_len"] = p.array_len;
      ps.push_back(std::move(po));
    }
    fo["params"] = std::move(ps);

    // Merge AST call sites + any IR-only calls not seen at AST level (e.g., fortified builtins)
    llvm::json::Array calls;
    std::set<std::string> seen_ast_callees;
    for (const auto &c : f.ast_calls) {
      seen_ast_callees.insert(c.callee);
      llvm::json::Object co;
      co["callee"] = c.callee;
      co["line"] = static_cast<int64_t>(c.line);
      co["in_loop"] = c.in_loop;
      if (c.const_len < 0) co["const_len"] = nullptr;
      else co["const_len"] = (c.const_len != 0);
      co["size_arg_has_nonconst_mul"] = c.size_arg_has_nonconst_mul;
      co["realloc_self_assign"] = c.realloc_self_assign;
      if (!c.callback_args.empty()) {
        llvm::json::Array cba;
        for (const auto &cb : c.callback_args) {
          llvm::json::Object cbo;
          cbo["fn"] = cb.fn;
          cbo["fn_param_type"] = type_to_json(cb.fn_param_type);
          cbo["ctx_arg_type"] = type_to_json(cb.ctx_arg_type);
          cba.push_back(std::move(cbo));
        }
        co["callback_args"] = std::move(cba);
      }
      calls.push_back(std::move(co));
    }
    for (const auto &ic : f.ir_calls) {
      if (seen_ast_callees.count(ic)) continue;
      llvm::json::Object co;
      co["callee"] = ic;
      co["line"] = 0;
      co["in_loop"] = false;
      co["const_len"] = nullptr;
      co["size_arg_has_nonconst_mul"] = false;
      co["realloc_self_assign"] = false;
      calls.push_back(std::move(co));
    }
    fo["calls"] = std::move(calls);

    llvm::json::Array refs;
    for (const auto &r : f.fn_refs) refs.push_back(r);
    fo["fn_refs"] = std::move(refs);
    fo["indirect_calls"] = static_cast<int64_t>(f.indirect_calls);
    fo["atomics"] = static_cast<int64_t>(f.atomics);
    llvm::json::Array atomic_ops;
    for (const auto &a : f.atomic_ops) {
      llvm::json::Object ao;
      ao["op"] = a.op;
      ao["ordering"] = a.ordering;
      if (a.has_failure) ao["failure_ordering"] = a.failure_ordering;
      else ao["failure_ordering"] = nullptr;
      atomic_ops.push_back(std::move(ao));
    }
    fo["atomic_ops"] = std::move(atomic_ops);
    fo["trap_sites"] = static_cast<int64_t>(f.trap_sites);
    fo["variable_copies"] = static_cast<int64_t>(f.variable_copies);
    fo["inline_asm"] = static_cast<int64_t>(f.inline_asm);
    fo["dyn_stack_allocs"] = static_cast<int64_t>(f.dyn_stack_allocs);
    fo["complexity"] = static_cast<int64_t>(f.complexity);
    if (!f.has_body_range) {
      fo["body_range"] = nullptr;
    } else {
      llvm::json::Object br;
      br["file"] = f.body_file;
      br["start_line"] = static_cast<int64_t>(f.body_start_line);
      br["start_col"] = static_cast<int64_t>(f.body_start_col);
      br["end_line"] = static_cast<int64_t>(f.body_end_line);
      fo["body_range"] = std::move(br);
    }
    fns.push_back(std::move(fo));
  }
  root["functions"] = std::move(fns);

  // declarations
  llvm::json::Array decls;
  for (const auto &d : g_facts.declarations) {
    llvm::json::Object doj;
    doj["name"] = d.name;
    doj["file"] = d.file;
    doj["line"] = static_cast<int64_t>(d.line);
    doj["linkage"] = d.linkage;
    doj["return_type"] = type_to_json(d.return_type);
    llvm::json::Array dps;
    for (const auto &p : d.params) dps.push_back(type_to_json(p));
    doj["params"] = std::move(dps);
    decls.push_back(std::move(doj));
  }
  root["declarations"] = std::move(decls);

  // bodies
  llvm::json::Array bodies;
  for (const auto &b : g_facts.bodies) {
    llvm::json::Object bo;
    bo["fn"] = b.fn;
    bo["file"] = b.file;
    llvm::json::Array nk, cs, ma, ins, lvs, nms;
    for (const auto &x : b.node_kinds) {
      llvm::json::Object xo;
      xo["kind"] = x.kind;
      xo["line"] = static_cast<int64_t>(x.line);
      nk.push_back(std::move(xo));
    }
    for (const auto &c : b.casts) cs.push_back(cast_to_json(c));
    for (const auto &m : b.member_accesses) {
      llvm::json::Object mo;
      mo["field"] = m.field;
      mo["record_id"] = m.record_id;
      if (m.record_name.empty()) mo["record_name"] = nullptr;
      else mo["record_name"] = m.record_name;
      mo["base_type"] = type_to_json(m.base_type);
      mo["line"] = static_cast<int64_t>(m.line);
      ma.push_back(std::move(mo));
    }
    for (const auto &in : b.inits) ins.push_back(init_to_json(in));
    for (const auto &lv : b.local_vars) {
      llvm::json::Object lo;
      lo["name"] = lv.name;
      lo["storage"] = lv.storage;
      lo["type"] = type_to_json(lv.type);
      lo["has_init"] = lv.has_init;
      lo["line"] = static_cast<int64_t>(lv.line);
      lvs.push_back(std::move(lo));
    }
    for (const auto &nu : b.null_macro_uses) {
      llvm::json::Object no;
      no["line"] = static_cast<int64_t>(nu.line);
      no["file"] = nu.file;
      nms.push_back(std::move(no));
    }
    bo["node_kinds"] = std::move(nk);
    bo["casts"] = std::move(cs);
    bo["member_accesses"] = std::move(ma);
    bo["inits"] = std::move(ins);
    bo["local_vars"] = std::move(lvs);
    bo["null_macro_uses"] = std::move(nms);
    bodies.push_back(std::move(bo));
  }
  root["bodies"] = std::move(bodies);

  // records
  llvm::json::Array recs;
  for (const auto &[id, r] : g_facts.records) {
    llvm::json::Object ro;
    ro["id"] = r.id;
    if (r.name.empty()) ro["name"] = nullptr;
    else ro["name"] = r.name;
    llvm::json::Array tns;
    for (const auto &tn : r.typedef_names) tns.push_back(tn);
    ro["typedef_names"] = std::move(tns);
    ro["tag"] = r.tag;
    ro["is_anonymous"] = r.is_anonymous;
    ro["decl_file"] = r.decl_file;
    ro["decl_line"] = static_cast<int64_t>(r.decl_line);
    if (r.enclosing_fn.empty()) ro["enclosing_fn"] = nullptr;
    else ro["enclosing_fn"] = r.enclosing_fn;
    ro["size_bytes"] = static_cast<int64_t>(r.size_bytes);
    ro["align_bytes"] = static_cast<int64_t>(r.align_bytes);
    ro["padding_bytes"] = static_cast<int64_t>(r.padding_bytes);
    llvm::json::Array fs;
    for (const auto &f : r.fields) {
      llvm::json::Object fo;
      fo["id"] = f.id;
      fo["name"] = f.name;
      fo["type"] = type_to_json(f.type);
      if (f.array_len.empty()) fo["array_len"] = nullptr;
      else fo["array_len"] = f.array_len;
      fo["offset_bytes"] = static_cast<int64_t>(f.offset_bytes);
      if (f.element_type) fo["element_type"] = type_to_json(*f.element_type);
      else fo["element_type"] = nullptr;
      fo["is_private"] = f.is_private;
      fo["line"] = static_cast<int64_t>(f.line);
      fs.push_back(std::move(fo));
    }
    ro["fields"] = std::move(fs);
    recs.push_back(std::move(ro));
  }
  root["records"] = std::move(recs);

  // enums
  llvm::json::Array ens;
  for (const auto &[id, e] : g_facts.enums) {
    if (e.id.empty()) continue;
    llvm::json::Object eo;
    eo["id"] = e.id;
    if (e.name.empty()) eo["name"] = nullptr;
    else eo["name"] = e.name;
    llvm::json::Array etns;
    for (const auto &tn : e.typedef_names) etns.push_back(tn);
    eo["typedef_names"] = std::move(etns);
    eo["decl_file"] = e.decl_file;
    eo["decl_line"] = static_cast<int64_t>(e.decl_line);
    eo["size_bytes"] = static_cast<int64_t>(e.size_bytes);
    eo["is_signed"] = e.is_signed;
    eo["underlying_type"] = type_to_json(e.underlying_type);
    llvm::json::Array evs;
    for (const auto &v : e.variants) {
      llvm::json::Object vo;
      vo["name"] = v.name;
      vo["value"] = v.value;
      evs.push_back(std::move(vo));
    }
    eo["variants"] = std::move(evs);
    ens.push_back(std::move(eo));
  }
  root["enums"] = std::move(ens);

  // globals
  llvm::json::Array gls;
  for (const auto &[gn, g] : g_facts.globals) {
    llvm::json::Object go;
    go["name"] = g.name;
    go["file"] = g.file;
    go["line"] = static_cast<int64_t>(g.line);
    go["linkage"] = g.linkage;
    go["type"] = type_to_json(g.type);
    go["has_init"] = g.has_init;
    llvm::json::Array refs, cs, ins;
    for (const auto &r : g.fn_refs) refs.push_back(r);
    for (const auto &c : g.casts) cs.push_back(cast_to_json(c));
    for (const auto &in : g.inits) ins.push_back(init_to_json(in));
    go["fn_refs"] = std::move(refs);
    go["casts"] = std::move(cs);
    go["inits"] = std::move(ins);
    gls.push_back(std::move(go));
  }
  root["globals"] = std::move(gls);

  // datum
  llvm::json::Object dat;
  if (g_facts.header_file.empty()) {
    dat["header"] = nullptr;
    dat["hash"] = nullptr;
  } else {
    dat["header"] = g_facts.header_file;
    dat["hash"] = g_facts.datum_hash.empty() ? std::string(16, '0') : g_facts.datum_hash;
  }
  llvm::json::Array ditems;
  for (const auto &it : g_facts.datum_items) {
    llvm::json::Object io;
    io["key"] = it.key;
    io["hash"] = it.hash;
    io["canonical"] = it.canonical;
    ditems.push_back(std::move(io));
  }
  dat["items"] = std::move(ditems);
  root["datum"] = std::move(dat);

  // macros
  llvm::json::Array macs;
  for (const auto &m : g_facts.macros) {
    llvm::json::Object mo;
    mo["name"] = m.name;
    mo["file"] = m.file;
    mo["line"] = static_cast<int64_t>(m.line);
    mo["is_function_like"] = m.is_function_like;
    llvm::json::Array mps;
    for (const auto &p : m.params) mps.push_back(p);
    mo["params"] = std::move(mps);
    mo["variadic"] = m.variadic;
    mo["body"] = m.body;
    macs.push_back(std::move(mo));
  }
  root["macros"] = std::move(macs);

  // preprocessor
  llvm::json::Object pp;
  pp["include_guard"] = g_facts.include_guard;
  pp["header_conditionals"] = static_cast<int64_t>(g_facts.header_conditionals);
  llvm::json::Array incs, ftms;
  for (const auto &in : g_facts.includes) {
    llvm::json::Object io;
    io["file"] = in.file;
    io["line"] = static_cast<int64_t>(in.line);
    io["target"] = in.target;
    io["is_angled"] = in.is_angled;
    incs.push_back(std::move(io));
  }
  for (const auto &f : g_facts.feature_test_macros) {
    llvm::json::Object fo;
    fo["name"] = f.name;
    fo["file"] = f.file;
    fo["line"] = static_cast<int64_t>(f.line);
    ftms.push_back(std::move(fo));
  }
  pp["includes"] = std::move(incs);
  pp["feature_test_macros"] = std::move(ftms);
  root["preprocessor"] = std::move(pp);

  // claims
  llvm::json::Object cl;
  llvm::json::Array claws, cinvs, cgens, ctots;
  for (const auto &l : g_facts.laws) {
    llvm::json::Object lo;
    lo["name"] = l.name;
    lo["status"] = l.status;
    llvm::json::Array lps;
    for (const auto &p : l.params) lps.push_back(type_to_json(p));
    lo["params"] = std::move(lps);
    claws.push_back(std::move(lo));
  }
  for (const auto &inv : g_facts.invariants) cinvs.push_back(inv);
  for (const auto &g : g_facts.generators) {
    llvm::json::Object go;
    go["name"] = g.name;
    llvm::json::Array gps;
    for (const auto &p : g.params) gps.push_back(type_to_json(p));
    go["params"] = std::move(gps);
    cgens.push_back(std::move(go));
  }
  for (const auto &t : g_facts.totals) ctots.push_back(t);
  cl["laws"] = std::move(claws);
  cl["invariants"] = std::move(cinvs);
  cl["generators"] = std::move(cgens);
  cl["totals"] = std::move(ctots);
  if (g_facts.evidence_floor.empty()) cl["evidence_floor"] = nullptr;
  else cl["evidence_floor"] = g_facts.evidence_floor;
  root["claims"] = std::move(cl);

  // diagnostics
  llvm::json::Array diags;
  for (const auto &d : g_facts.diagnostics) {
    llvm::json::Object doj;
    doj["severity"] = d.severity;
    doj["message"] = d.message;
    doj["file"] = d.file;
    doj["line"] = static_cast<int64_t>(d.line);
    if (d.flag.empty()) doj["flag"] = nullptr;
    else doj["flag"] = d.flag;
    diags.push_back(std::move(doj));
  }
  root["diagnostics"] = std::move(diags);

  std::error_code ec;
  fs::path out_p(g_facts.out_path);
  if (out_p.has_parent_path()) fs::create_directories(out_p.parent_path(), ec);
  std::string tmp_path = g_facts.out_path + ".tmp";
  llvm::raw_fd_ostream os(tmp_path, ec);
  if (!ec) {
    os << llvm::formatv("{0:2}\n", llvm::json::Value(std::move(root)));
    os.close();
    fs::rename(tmp_path, g_facts.out_path, ec);
  }
}

// ---- Preprocessor callbacks ----
class CaratPPCallbacks : public PPCallbacks {
  Preprocessor &PP;
  SourceManager &SM;
  std::vector<std::pair<std::string, std::string>> hdr_directives;
  std::string hdr_guard_macro;
  bool saw_pragma_once = false;

public:
  CaratPPCallbacks(Preprocessor &pp) : PP(pp), SM(pp.getSourceManager()) {}

  void FileChanged(SourceLocation Loc, FileChangeReason Reason, SrcMgr::CharacteristicKind, FileID) override {
    (void)Loc;
    (void)Reason;
  }

  void InclusionDirective(SourceLocation HashLoc, const Token &IncludeTok, StringRef FileName,
                          bool IsAngled, CharSourceRange, OptionalFileEntryRef, StringRef,
                          StringRef, const Module *, bool, SrcMgr::CharacteristicKind) override {
    (void)IncludeTok;
    PresumedLoc PL = SM.getPresumedLoc(HashLoc);
    if (!PL.isValid()) return;
    std::string f = norm_path(PL.getFilename());
    if (!is_project_file(f)) return;
    g_facts.includes.push_back({f, PL.getLine(), FileName.str(), IsAngled});
  }

  void PragmaDirective(SourceLocation Loc, PragmaIntroducerKind) override {
    PresumedLoc PL = SM.getPresumedLoc(Loc);
    if (!PL.isValid()) return;
    std::string f = norm_path(PL.getFilename());
    if (!g_facts.header_file.empty() && f == g_facts.header_file) {
      bool invalid = false;
      StringRef line = SM.getBufferData(SM.getFileID(Loc), &invalid);
      if (!invalid) {
        auto off = SM.getFileOffset(Loc);
        auto eol = line.find('\n', off);
        StringRef rest = line.slice(off, eol);
        if (rest.contains("once")) {
          saw_pragma_once = true;
          g_facts.include_guard = true;
        }
      }
    }
  }

  void If(SourceLocation Loc, SourceRange, ConditionValueKind) override { record_cond(Loc, "if"); }
  void Ifdef(SourceLocation Loc, const Token &, const MacroDefinition &) override { record_cond(Loc, "ifdef"); }
  void Ifndef(SourceLocation Loc, const Token &Tok, const MacroDefinition &) override {
    PresumedLoc PL = SM.getPresumedLoc(Loc);
    if (PL.isValid()) {
      std::string f = norm_path(PL.getFilename());
      if (!g_facts.header_file.empty() && f == g_facts.header_file && hdr_directives.empty())
        hdr_guard_macro = Tok.getIdentifierInfo()->getName().str();
    }
    record_cond(Loc, "ifndef");
  }
  void Elif(SourceLocation Loc, SourceRange, ConditionValueKind, SourceLocation) override { record_cond(Loc, "elif"); }

  void record_cond(SourceLocation Loc, const char *kind) {
    PresumedLoc PL = SM.getPresumedLoc(Loc);
    if (!PL.isValid()) return;
    std::string f = norm_path(PL.getFilename());
    if (!g_facts.header_file.empty() && f == g_facts.header_file) {
      hdr_directives.push_back({kind, ""});
      g_facts.header_conditionals++;
    }
  }

  void MacroDefined(const Token &MacroNameTok, const MacroDirective *MD) override {
    const MacroInfo *MI = MD->getMacroInfo();
    if (!MI) return;
    if (SM.isInSystemHeader(MacroNameTok.getLocation()) ||
        SM.isWrittenInBuiltinFile(MacroNameTok.getLocation()) ||
        SM.isWrittenInCommandLineFile(MacroNameTok.getLocation()))
      return;
    PresumedLoc PL = SM.getPresumedLoc(MacroNameTok.getLocation());
    if (!PL.isValid()) return;
    std::string f = norm_path(PL.getFilename());
    if (!is_project_file(f) || f.rfind("include/", 0) == 0) return;

    std::string name = MacroNameTok.getIdentifierInfo()->getName().str();
    if (name == "_POSIX_C_SOURCE" || name == "_GNU_SOURCE" || name == "_XOPEN_SOURCE" ||
        name == "_DEFAULT_SOURCE" || name == "_DARWIN_C_SOURCE") {
      g_facts.feature_test_macros.push_back({name, f, PL.getLine()});
    }

    // Reconstruct raw body from tokens
    std::string body;
    for (unsigned i = 0; i < MI->getNumTokens(); ++i) {
      const Token &T = MI->getReplacementToken(i);
      if (i > 0 && T.hasLeadingSpace()) body.push_back(' ');
      body += PP.getSpelling(T);
    }
    body = collapse_ws(body);

    if (!g_facts.header_file.empty() && f == g_facts.header_file) {
      if (hdr_directives.size() == 1 && hdr_directives[0].first == "ifndef" &&
          name == hdr_guard_macro && !MI->isFunctionLike() && body.empty()) {
        hdr_directives.push_back({"define", name});
        g_facts.include_guard = true;
        if (g_facts.header_conditionals > 0) g_facts.header_conditionals -= 1;
        return; // include guard macro
      }
    }

    MacroFact mf;
    mf.name = name;
    mf.file = f;
    mf.line = PL.getLine();
    mf.is_function_like = MI->isFunctionLike();
    mf.variadic = MI->isVariadic();
    if (MI->isFunctionLike()) {
      for (const auto *II : MI->params()) {
        if (II) mf.params.push_back(II->getName().str());
      }
    }
    mf.body = body;
    g_facts.macros.push_back(std::move(mf));
  }

  void MacroExpands(const Token &MacroNameTok, const MacroDefinition &, SourceRange Range,
                    const MacroArgs *) override {
    if (MacroNameTok.getIdentifierInfo()->getName() != "NULL") return;
    PresumedLoc PL = SM.getPresumedLoc(SM.getExpansionLoc(Range.getBegin()));
    if (!PL.isValid()) return;
    std::string f = norm_path(PL.getFilename());
    if (!is_project_file(f) || f.rfind("include/", 0) == 0) return;
    g_facts.all_null_uses.push_back({PL.getLine(), f});
  }

  void EndOfMainFile() override {
    if (g_facts.header_file.empty()) {
      g_facts.include_guard = true;
      g_facts.header_conditionals = 0;
      return;
    }
    bool guarded = saw_pragma_once ||
                   (hdr_directives.size() >= 2 && hdr_directives[0].first == "ifndef" &&
                    hdr_directives[1].first == "define" && hdr_directives[1].second == hdr_guard_macro);
    g_facts.include_guard = guarded;
    if (guarded && !saw_pragma_once && g_facts.header_conditionals > 0)
      g_facts.header_conditionals -= 1;
  }
};

// ---- Diagnostic consumer ----
class CaratDiagConsumer : public DiagnosticConsumer {
  DiagnosticConsumer *Orig = nullptr;
  std::unique_ptr<DiagnosticConsumer> OwnedOrig;
  SourceManager *SM = nullptr;
  DiagnosticsEngine *DE = nullptr;

public:
  CaratDiagConsumer(DiagnosticConsumer *orig, bool owns, DiagnosticsEngine *de)
      : Orig(orig), DE(de) {
    if (owns) OwnedOrig.reset(orig);
  }
  void setSourceManager(SourceManager *sm) { SM = sm; }

  void HandleDiagnostic(DiagnosticsEngine::Level Level, const Diagnostic &Info) override {
    if (Orig) Orig->HandleDiagnostic(Level, Info);
    if (Level != DiagnosticsEngine::Error && Level != DiagnosticsEngine::Fatal &&
        Level != DiagnosticsEngine::Warning)
      return;
    llvm::SmallString<256> msg;
    Info.FormatDiagnostic(msg);
    std::string sev = (Level == DiagnosticsEngine::Warning) ? "warning" : "error";
    std::string file;
    unsigned line = 0;
    if (SM && Info.getLocation().isValid()) {
      PresumedLoc PL = SM->getPresumedLoc(Info.getLocation());
      if (PL.isValid()) {
        file = norm_path(PL.getFilename());
        line = PL.getLine();
      }
    }
    std::string flag;
    if (DE && DE->getDiagnosticIDs()) {
      auto opt = DE->getDiagnosticIDs()->getWarningOptionForDiag(Info.getID());
      if (!opt.empty()) flag = "-W" + opt.str();
    }
    g_facts.diagnostics.push_back({sev, msg.str().str(), file, line, flag});
  }
};

// ---- AST Visitor ----
static bool is_const_ast_expr(const Expr *E) {
  if (!E) return false;
  E = E->IgnoreParenImpCasts();
  if (isa<IntegerLiteral>(E) || isa<UnaryExprOrTypeTraitExpr>(E)) return true;
  if (const auto *BO = dyn_cast<BinaryOperator>(E))
    return is_const_ast_expr(BO->getLHS()) && is_const_ast_expr(BO->getRHS());
  if (const auto *CE = dyn_cast<CStyleCastExpr>(E))
    return is_const_ast_expr(CE->getSubExpr());
  return false;
}

static bool has_nonconst_mul(const Expr *E) {
  if (!E) return false;
  E = E->IgnoreParenImpCasts();
  if (isa<UnaryExprOrTypeTraitExpr>(E)) return false;
  if (const auto *BO = dyn_cast<BinaryOperator>(E)) {
    if (BO->getOpcode() == BO_Mul &&
        !(is_const_ast_expr(BO->getLHS()) && is_const_ast_expr(BO->getRHS())))
      return true;
    return has_nonconst_mul(BO->getLHS()) || has_nonconst_mul(BO->getRHS());
  }
  for (const Stmt *Ch : E->children()) {
    if (const auto *CE = dyn_cast_or_null<Expr>(Ch))
      if (has_nonconst_mul(CE)) return true;
  }
  return false;
}

static std::string expr_key(const Expr *E) {
  if (!E) return "";
  E = E->IgnoreParenImpCasts();
  std::string k = E->getStmtClassName();
  if (const auto *DRE = dyn_cast<DeclRefExpr>(E)) k += ":" + DRE->getNameInfo().getAsString();
  else if (const auto *ME = dyn_cast<MemberExpr>(E)) k += ":" + ME->getMemberDecl()->getNameAsString();
  else if (const auto *BO = dyn_cast<BinaryOperator>(E)) k += ":" + BO->getOpcodeStr().str();
  k += "(";
  bool first = true;
  for (const Stmt *Ch : E->children()) {
    if (const auto *CE = dyn_cast_or_null<Expr>(Ch)) {
      if (!first) k += ",";
      first = false;
      k += expr_key(CE);
    }
  }
  k += ")";
  return k;
}

static bool is_goto_guard(const IfStmt *IS) {
  if (IS->getElse()) return false;
  const Stmt *T = IS->getThen();
  if (isa<GotoStmt>(T)) return true;
  if (const auto *CS = dyn_cast<CompoundStmt>(T))
    return CS->size() == 1 && isa<GotoStmt>(CS->body_front());
  return false;
}

static std::string norm_pthread_typedef_values(std::string s) {
  static const std::regex pthread_ty(
      R"('(pthread_t|pthread_mutex_t|pthread_cond_t)':'[^']*')",
      std::regex::optimize);
  return std::regex_replace(s, pthread_ty, "'$1':'$1'");
}

// LP64 stdint typedefs desugar to unsigned long/long on Linux and unsigned long long/long long on
// Darwin; normalize so datum hashes match across LP64 hosts.
static std::string norm_lp64_stdint_desugar(std::string s) {
  const std::string ph_ld = std::string(1, '\x01') + "CARAT_LD" + std::string(1, '\x01');
  const std::string ph_ull = std::string(1, '\x01') + "CARAT_ULL" + std::string(1, '\x01');
  const std::string ph_ll = std::string(1, '\x01') + "CARAT_LL" + std::string(1, '\x01');
  const std::string ph_sz = std::string(1, '\x01') + "CARAT_SZ" + std::string(1, '\x01');
  const std::string ph_ptrdiff = std::string(1, '\x01') + "CARAT_PTRDIFF" + std::string(1, '\x01');
  const std::string ph_ssize = std::string(1, '\x01') + "CARAT_SSIZE" + std::string(1, '\x01');
  const std::string ph_uintptr = std::string(1, '\x01') + "CARAT_UINTPTR" + std::string(1, '\x01');
  const std::string ph_intptr = std::string(1, '\x01') + "CARAT_INTPTR" + std::string(1, '\x01');
  auto replace_all = [](std::string &str, const std::string &from, const std::string &to) {
    if (from.empty()) return;
    size_t pos = 0;
    while ((pos = str.find(from, pos)) != std::string::npos) {
      str.replace(pos, from.size(), to);
      pos += to.size();
    }
  };
  // LP64: Linux desugars uint64/int64 typedef values with long, not long long. Do not rewrite the
  // typedef name token (e.g. keep 'uint32_t':'unsigned int').
  replace_all(s, "'uint64_t':'unsigned long'", "'uint64_t':'unsigned long long'");
  replace_all(s, "'int64_t':'long'", "'int64_t':'long long'");
  replace_all(s, "'uint64_t *':'unsigned long *'", "'uint64_t *':'unsigned long long *'");
  replace_all(s, "'int64_t *':'long *'", "'int64_t *':'long long *'");
  replace_all(s, "'__uint64_t':'unsigned long'", "'__uint64_t':'unsigned long long'");
  replace_all(s, "'__int64_t':'long'", "'__int64_t':'long long'");
  // size_t / ptrdiff / ssize / pointer integers stay '…':'unsigned long' or '…':'long' on both hosts.
  replace_all(s, "'size_t':'unsigned long'", ph_sz);
  replace_all(s, "'ptrdiff_t':'long'", ph_ptrdiff);
  replace_all(s, "'ssize_t':'long'", ph_ssize);
  replace_all(s, "'uintptr_t':'unsigned long'", ph_uintptr);
  replace_all(s, "'intptr_t':'long'", ph_intptr);
  replace_all(s, "long double", ph_ld);
  replace_all(s, "_Bool", "bool");
  replace_all(s, "unsigned long long", ph_ull);
  replace_all(s, "unsigned long int", "unsigned long long int");
  replace_all(s, "unsigned long", "unsigned long long");
  replace_all(s, ph_ull, "unsigned long long");
  replace_all(s, "long long int", ph_ll);
  replace_all(s, "long long unsigned", ph_ll);
  replace_all(s, "long long", ph_ll);
  replace_all(s, "long int", "long long int");
  static const std::regex bare_long(R"(\blong\b)");
  s = std::regex_replace(s, bare_long, "long long");
  replace_all(s, ph_ll, "long long");
  replace_all(s, ph_ld, "long double");
  replace_all(s, ph_sz, "'size_t':'unsigned long'");
  replace_all(s, ph_ptrdiff, "'ptrdiff_t':'long'");
  replace_all(s, ph_ssize, "'ssize_t':'long'");
  replace_all(s, ph_uintptr, "'uintptr_t':'unsigned long'");
  replace_all(s, ph_intptr, "'intptr_t':'long'");
  return s;
}

static unsigned dump_line_prefix_len(const std::string &line) {
  size_t i = 0;
  while (i < line.size() && (line[i] == '|' || line[i] == '`' || line[i] == ' ')) ++i;
  return static_cast<unsigned>(i);
}

static bool is_paren_expr_dump_line(const std::string &line) {
  size_t i = 0;
  while (i < line.size() && (line[i] == '|' || line[i] == '`' || line[i] == ' ')) ++i;
  if (i < line.size() && line[i] == '-') ++i;
  while (i < line.size() && line[i] == ' ') ++i;
  return line.size() >= i + 9 && line.compare(i, 9, "ParenExpr") == 0;
}

static std::string canonicalize_ast_dump_line(const std::string &line, unsigned depth_override,
                                              bool use_depth_override) {
  size_t i = 0;
  while (i < line.size() && (line[i] == '|' || line[i] == '`' || line[i] == ' ')) ++i;
  unsigned depth = use_depth_override ? depth_override : static_cast<unsigned>(i);
  if (i < line.size() && line[i] == '-') ++i;
  std::string s = line.substr(i);
  // Strip hex pointer addresses and <...> source ranges outside quotes
  std::string out;
  bool in_dq = false, in_sq = false;
  for (size_t j = 0; j < s.size(); ++j) {
    char c = s[j];
    if (c == '"' && !in_sq && (j == 0 || s[j - 1] != '\\')) in_dq = !in_dq;
    else if (c == '\'' && !in_dq && (j == 0 || s[j - 1] != '\\')) in_sq = !in_sq;
    if (!in_dq && !in_sq) {
      if (c == '<') {
        int depth_a = 1;
        size_t k = j + 1;
        while (k < s.size() && depth_a > 0) {
          if (s[k] == '<') ++depth_a;
          else if (s[k] == '>') --depth_a;
          ++k;
        }
        if (depth_a == 0) {
          j = k - 1;
          continue;
        }
      }
      if (c == '0' && j + 2 < s.size() && s[j + 1] == 'x' && std::isxdigit(static_cast<unsigned char>(s[j + 2]))) {
        j += 2;
        while (j + 1 < s.size() && std::isxdigit(static_cast<unsigned char>(s[j + 1]))) ++j;
        continue;
      }
    }
    out.push_back(c);
  }
  // Strip trailing/header sloc tokens like line:1:2, col:5, file.h:1:2, implicit, used, referenced before decl name
  std::istringstream iss(out);
  std::vector<std::string> toks;
  std::string tok;
  while (iss >> tok) toks.push_back(tok);
  std::vector<std::string> kept;
  for (size_t idx = 0; idx < toks.size(); ++idx) {
    const std::string &t = toks[idx];
    if (t.rfind("line:", 0) == 0 || t.rfind("col:", 0) == 0) continue;
    if (t.find(".h:") != std::string::npos || t.find(".c:") != std::string::npos) continue;
    if (idx > 0 && idx <= 3 && (t == "used" || t == "referenced" || t == "implicit")) continue;
    kept.push_back(t);
  }
  std::string joined;
  for (size_t idx = 0; idx < kept.size(); ++idx) {
    if (idx > 0) joined.push_back(' ');
    joined += kept[idx];
  }
  joined = norm_pthread_typedef_values(joined);
  joined = norm_lp64_stdint_desugar(joined);
  return std::to_string(depth) + ":" + joined;
}

class CaratASTVisitor : public RecursiveASTVisitor<CaratASTVisitor> {
  ASTContext &Ctx;
  SourceManager &SM;
  std::string cur_fn;
  std::string cur_fn_file;
  BodyFact *cur_body = nullptr;
  FnFact *cur_fn_fact = nullptr;
  unsigned loop_depth = 0;
  unsigned cur_comp = 1;
  std::set<std::string> cur_null_lines;

public:
  CaratASTVisitor(ASTContext &ctx) : Ctx(ctx), SM(ctx.getSourceManager()) {}
  bool shouldVisitImplicitCode() const { return true; }

  std::string loc_file(SourceLocation L) const {
    if (L.isInvalid()) return "";
    PresumedLoc PL = SM.getPresumedLoc(SM.getExpansionLoc(L));
    return PL.isValid() ? norm_path(PL.getFilename()) : "";
  }
  unsigned loc_line(SourceLocation L) {
    if (L.isInvalid()) return 0;
    PresumedLoc PL = SM.getPresumedLoc(SM.getExpansionLoc(L));
    return PL.isValid() ? PL.getLine() : 0;
  }

  bool VisitRecordDecl(RecordDecl *RD) {
    if (!RD->isCompleteDefinition()) return true;
    std::string f = loc_file(RD->getLocation());
    if (!is_project_file(f)) return true;
    std::string id = ptr_id(RD->getCanonicalDecl());
    RecordFact rf;
    rf.id = id;
    rf.name = RD->getNameAsString();
    rf.tag = RD->isUnion() ? "union" : "struct";
    rf.is_anonymous = rf.name.empty();
    rf.decl_file = f;
    rf.decl_line = loc_line(RD->getLocation());
    rf.enclosing_fn = cur_fn;
    if (!RD->isInvalidDecl()) {
      const ASTRecordLayout &layout = Ctx.getASTRecordLayout(RD);
      rf.size_bytes = layout.getSize().getQuantity();
      rf.align_bytes = layout.getAlignment().getQuantity();
      uint64_t fields_sum = 0;
      unsigned field_idx = 0;
      for (const FieldDecl *FD : RD->fields()) {
        FieldFact ff;
        ff.id = ptr_id(FD->getCanonicalDecl());
        ff.name = FD->getNameAsString();
        ff.type = make_type_ref(FD->getType(), Ctx);
        if (const auto *CAT = Ctx.getAsConstantArrayType(FD->getType())) {
          ff.array_len = std::to_string(CAT->getSize().getZExtValue());
          ff.element_type = make_type_ref(CAT->getElementType(), Ctx);
        }
        ff.offset_bytes = layout.getFieldOffset(field_idx) / 8;
        ff.is_private = !ff.name.empty() && ff.name[0] == '_';
        ff.line = loc_line(FD->getLocation());
        if (!RD->isUnion()) fields_sum += Ctx.getTypeSizeInChars(FD->getType()).getQuantity();
        else fields_sum = std::max<uint64_t>(fields_sum, Ctx.getTypeSizeInChars(FD->getType()).getQuantity());
        rf.fields.push_back(std::move(ff));
        ++field_idx;
      }
      if (rf.size_bytes > fields_sum) rf.padding_bytes = rf.size_bytes - fields_sum;
    }
    auto it = g_facts.records.find(id);
    if (it != g_facts.records.end()) rf.typedef_names = std::move(it->second.typedef_names);
    g_facts.records[id] = std::move(rf);
    return true;
  }

  bool VisitEnumDecl(EnumDecl *ED) {
    if (!ED->isCompleteDefinition()) return true;
    if (ED->isImplicit()) return true;
    std::string f = loc_file(ED->getLocation());
    if (!is_project_file(f)) return true;
    std::string id = ptr_id(ED->getCanonicalDecl());
    EnumFact ef;
    ef.id = id;
    ef.name = ED->getNameAsString();
    ef.decl_file = f;
    ef.decl_line = loc_line(ED->getLocation());
    if (!ED->isInvalidDecl()) {
      QualType int_ty = ED->getIntegerType();
      if (!int_ty.isNull()) {
        ef.size_bytes = Ctx.getTypeSizeInChars(int_ty).getQuantity();
        ef.is_signed = int_ty->isSignedIntegerType();
        ef.underlying_type = make_type_ref(int_ty, Ctx);
      }
    }
    for (const EnumConstantDecl *ECD : ED->enumerators())
      ef.variants.push_back({ECD->getNameAsString(), ECD->getInitVal().getExtValue()});
    // VisitTypedefNameDecl may have run first and recorded the alias.
    auto it = g_facts.enums.find(id);
    if (it != g_facts.enums.end()) ef.typedef_names = std::move(it->second.typedef_names);
    g_facts.enums[id] = std::move(ef);
    return true;
  }

  bool VisitTypedefNameDecl(TypedefNameDecl *TD) {
    QualType qt = TD->getUnderlyingType().getCanonicalType();
    if (const auto *RT = qt->getAs<RecordType>()) {
      std::string id = ptr_id(RT->getDecl()->getCanonicalDecl());
      g_facts.records[id].typedef_names.insert(TD->getNameAsString());
    } else if (const auto *ET = qt->getAs<EnumType>()) {
      if (const auto *ED = ET->getDecl()) {
        std::string ef = loc_file(ED->getLocation());
        if (is_project_file(ef)) {
          std::string id = ptr_id(ED->getCanonicalDecl());
          g_facts.enums[id].typedef_names.insert(TD->getNameAsString());
        }
      }
    }
    return true;
  }

  bool TraverseFunctionDecl(FunctionDecl *FD) {
    std::string f = loc_file(FD->getLocation());
    if (!is_project_file(f)) return true;
    bool in_proj = f.rfind("include/", 0) != 0;
    if (!FD->isImplicit() && in_proj) {
      DeclFact df;
      df.name = FD->getNameAsString();
      df.file = f;
      df.line = loc_line(FD->getLocation());
      df.linkage = (FD->getStorageClass() == SC_Static) ? "internal" : "external";
      df.return_type = make_type_ref(FD->getReturnType(), Ctx);
      for (const ParmVarDecl *PV : FD->parameters())
        df.params.push_back(make_type_ref(PV->getType(), Ctx));
      g_facts.declarations.push_back(std::move(df));
    }

    // Record function signature & annotations for any project/include function
    std::string fname = FD->getNameAsString();
    bool is_internal = FD->getStorageClass() == SC_Static;
    std::string key = is_internal ? (g_facts.module_name + "::" + fname) : fname;
    FnFact &ff = g_facts.functions[key];
    ff.name = fname;
    ff.key = key;
    ff.linkage = is_internal ? "internal" : "external";
    if (!FD->hasBody() && ff.file.empty()) ff.file = f;
    if (ff.return_type.written.empty()) ff.return_type = make_type_ref(FD->getReturnType(), Ctx);
    if (ff.params.empty()) {
      for (const ParmVarDecl *PV : FD->parameters()) {
        ParamFact pf;
        pf.name = PV->getNameAsString();
        pf.type = make_type_ref(PV->getType(), Ctx);
        if (const auto *CAT = Ctx.getAsConstantArrayType(PV->getOriginalType()))
          pf.array_len = std::to_string(CAT->getSize().getZExtValue());
        ff.params.push_back(std::move(pf));
      }
    }
    for (const auto *Attr : FD->specific_attrs<AnnotateAttr>()) {
      std::string s = Attr->getAnnotation().str();
      if (std::find(ff.annotations.begin(), ff.annotations.end(), s) == ff.annotations.end())
        ff.annotations.push_back(s);
    }

    // Claims in header
    if (!g_facts.header_file.empty() && f == g_facts.header_file) {
      std::string law_st = ann_value(ff, "carat:law:");
      if (!law_st.empty()) {
        ClaimLawFact clf{fname, law_st, {}};
        for (const auto &p : ff.params) clf.params.push_back(p.type);
        g_facts.laws.push_back(std::move(clf));
      }
      if (has_ann(ff, "carat:invariant") &&
          std::find(g_facts.invariants.begin(), g_facts.invariants.end(), fname) == g_facts.invariants.end())
        g_facts.invariants.push_back(fname);
      if (has_ann(ff, "carat:generator")) {
        ClaimGenFact cgf{fname, {}};
        for (const auto &p : ff.params) cgf.params.push_back(p.type);
        g_facts.generators.push_back(std::move(cgf));
      }
      if (!is_internal && has_ann(ff, "carat:total") &&
          std::find(g_facts.totals.begin(), g_facts.totals.end(), fname) == g_facts.totals.end())
        g_facts.totals.push_back(fname);
    }

    if (!FD->doesThisDeclarationHaveABody()) return true;

    ff.defined = true;
    ff.file = f;
    std::string prev_fn = cur_fn;
    std::string prev_file = cur_fn_file;
    BodyFact *prev_body = cur_body;
    FnFact *prev_ff = cur_fn_fact;
    unsigned prev_comp = cur_comp;

    cur_fn = fname;
    cur_fn_file = f;
    cur_fn_fact = &ff;
    cur_comp = 1;

    if (const Stmt *Body = FD->getBody()) {
      PresumedLoc B = SM.getPresumedLoc(SM.getExpansionLoc(Body->getBeginLoc()));
      PresumedLoc E = SM.getPresumedLoc(SM.getExpansionLoc(Body->getEndLoc()));
      if (B.isValid() && E.isValid()) {
        ff.has_body_range = true;
        ff.body_file = norm_path(B.getFilename());
        ff.body_start_line = B.getLine();
        ff.body_start_col = B.getColumn();
        ff.body_end_line = E.getLine();
      }
    }

    BodyFact bf;
    if (in_proj) {
      bf.fn = fname;
      bf.file = f;
      g_facts.bodies.push_back(std::move(bf));
      cur_body = &g_facts.bodies.back();
      for (const auto &nu : g_facts.all_null_uses) {
        if (nu.file == f && ff.has_body_range && nu.line >= ff.body_start_line && nu.line <= ff.body_end_line)
          cur_body->null_macro_uses.push_back(nu);
      }
    } else {
      cur_body = nullptr;
    }

    bool res = RecursiveASTVisitor<CaratASTVisitor>::TraverseFunctionDecl(FD);
    ff.complexity = cur_comp;

    cur_fn = prev_fn;
    cur_fn_file = prev_file;
    cur_body = prev_body;
    cur_fn_fact = prev_ff;
    cur_comp = prev_comp;
    return res;
  }

  bool TraverseVarDecl(VarDecl *VD) {
    std::string f = loc_file(VD->getLocation());
    bool in_proj = is_project_file(f) && f.rfind("include/", 0) != 0;
    if (in_proj && VD->isFileVarDecl()) {
      GlobalFact gf;
      gf.name = VD->getNameAsString();
      gf.file = f;
      gf.line = loc_line(VD->getLocation());
      gf.linkage = (VD->getStorageClass() == SC_Static) ? "internal" : "external";
      gf.type = make_type_ref(VD->getType(), Ctx);
      gf.has_init = VD->hasInit();
      g_facts.globals[gf.name] = std::move(gf);
    } else if (cur_body && VD->isLocalVarDecl()) {
      LocalVarFact lv;
      lv.name = VD->getNameAsString();
      lv.storage = (VD->getStorageClass() == SC_Static) ? "static"
                 : (VD->getStorageClass() == SC_Extern) ? "extern" : "auto";
      lv.type = make_type_ref(VD->getType(), Ctx);
      lv.has_init = VD->hasInit();
      lv.line = loc_line(VD->getLocation());
      cur_body->local_vars.push_back(std::move(lv));
    }
    return RecursiveASTVisitor<CaratASTVisitor>::TraverseVarDecl(VD);
  }

  bool complexity_counts_in_user_code(const Stmt *S) const {
    if (!S) return false;
    SourceLocation L = S->getBeginLoc();
    if (L.isInvalid()) return false;
    if (SM.isInSystemHeader(L)) return false;
    SourceLocation spell = SM.getSpellingLoc(L);
    if (spell.isValid() && SM.isInSystemHeader(spell)) return false;
    return is_project_file(loc_file(L));
  }

  bool TraverseStmt(Stmt *S) {
    if (!S) return true;
    if (cur_body) {
      cur_body->node_kinds.push_back({S->getStmtClassName(), loc_line(S->getBeginLoc())});
    }
    const bool count_comp = complexity_counts_in_user_code(S);
    if (count_comp) {
      if (const auto *IS = dyn_cast<IfStmt>(S)) {
        if (!is_goto_guard(IS)) ++cur_comp;
      } else if (isa<ForStmt>(S) || isa<WhileStmt>(S) || isa<DoStmt>(S) ||
                 isa<CaseStmt>(S) || isa<ConditionalOperator>(S)) {
        ++cur_comp;
      } else if (const auto *BO = dyn_cast<BinaryOperator>(S)) {
        if (BO->getOpcode() == BO_LAnd || BO->getOpcode() == BO_LOr) ++cur_comp;
      }
    }

    bool is_loop = isa<ForStmt>(S) || isa<WhileStmt>(S) || isa<DoStmt>(S);
    if (is_loop) ++loop_depth;
    bool res = RecursiveASTVisitor<CaratASTVisitor>::TraverseStmt(S);
    if (is_loop) --loop_depth;
    return res;
  }

  bool VisitCastExpr(CastExpr *CE) {
    std::string f = loc_file(CE->getBeginLoc());
    if (!is_project_file(f) || f.rfind("include/", 0) == 0) return true;
    CastFact cf;
    cf.expr_kind = isa<ImplicitCastExpr>(CE) ? "ImplicitCastExpr"
                 : isa<CStyleCastExpr>(CE)   ? "CStyleCastExpr" : "Other";
    cf.cast_kind = CE->getCastKindName();
    cf.from = make_type_ref(CE->getSubExpr()->getType(), Ctx);
    cf.to = make_type_ref(CE->getType(), Ctx);
    cf.line = loc_line(CE->getBeginLoc());
    if (const auto *IL = dyn_cast<IntegerLiteral>(CE->getSubExpr()->IgnoreParenImpCasts()))
      cf.from_is_zero_literal = (IL->getValue() == 0);
    if (cur_body) cur_body->casts.push_back(std::move(cf));
    else if (!cur_fn_fact) {
      // File-scope cast inside a global initializer
      if (!g_facts.globals.empty()) {
        // Attach to last global in same file
        for (auto it = g_facts.globals.rbegin(); it != g_facts.globals.rend(); ++it) {
          if (it->second.file == f) { it->second.casts.push_back(std::move(cf)); break; }
        }
      }
    }
    return true;
  }

  bool VisitInitListExpr(InitListExpr *ILE) {
    if (ILE->isSyntacticForm() && ILE->getSemanticForm()) return true;
    std::string f = loc_file(ILE->getBeginLoc());
    if (!is_project_file(f) || f.rfind("include/", 0) == 0) return true;
    InitFact inf{"InitListExpr", make_type_ref(ILE->getType(), Ctx), loc_line(ILE->getBeginLoc())};
    if (cur_body) cur_body->inits.push_back(std::move(inf));
    else {
      for (auto it = g_facts.globals.rbegin(); it != g_facts.globals.rend(); ++it) {
        if (it->second.file == f) { it->second.inits.push_back(std::move(inf)); break; }
      }
    }
    return true;
  }

  bool VisitImplicitValueInitExpr(ImplicitValueInitExpr *IVE) {
    std::string f = loc_file(IVE->getBeginLoc());
    if (!f.empty() && (!is_project_file(f) || f.rfind("include/", 0) == 0)) return true;
    if (f.empty() && !cur_body) return true;
    InitFact inf{"ImplicitValueInitExpr", make_type_ref(IVE->getType(), Ctx), loc_line(IVE->getBeginLoc())};
    if (cur_body) cur_body->inits.push_back(std::move(inf));
    return true;
  }

  bool VisitMemberExpr(MemberExpr *ME) {
    if (!cur_body) return true;
    const ValueDecl *VD = ME->getMemberDecl();
    std::string fname = VD->getNameAsString();
    if (fname.empty() || fname[0] != '_') return true;
    MemberAccessFact ma;
    ma.field = fname;
    if (const auto *FD = dyn_cast<FieldDecl>(VD)) {
      const auto *RD = cast<RecordDecl>(FD->getParent()->getCanonicalDecl());
      ma.record_id = ptr_id(RD);
      ma.record_name = RD->getNameAsString();
    }
    ma.base_type = make_type_ref(ME->getBase()->getType(), Ctx);
    ma.line = loc_line(ME->getBeginLoc());
    cur_body->member_accesses.push_back(std::move(ma));
    return true;
  }

  bool VisitBinaryOperator(BinaryOperator *BO) {
    if (!cur_fn_fact || BO->getOpcode() != BO_Assign) return true;
    const Expr *RHS = BO->getRHS()->IgnoreParenImpCasts();
    if (const auto *CE = dyn_cast<CStyleCastExpr>(RHS)) RHS = CE->getSubExpr()->IgnoreParenImpCasts();
    if (const auto *Call = dyn_cast<CallExpr>(RHS)) {
      if (const FunctionDecl *Callee = Call->getDirectCallee()) {
        std::string cname = Callee->getNameAsString();
        if ((cname == "realloc" || cname == "reallocf") && Call->getNumArgs() >= 1 &&
            expr_key(Call->getArg(0)) == expr_key(BO->getLHS())) {
          // Mark on matching call site (or record synthetic call entry if needed)
          for (auto &cs : cur_fn_fact->ast_calls) {
            if (cs.callee == cname && cs.line == loc_line(Call->getBeginLoc())) {
              cs.realloc_self_assign = true;
              return true;
            }
          }
          CallSiteFact csf;
          csf.callee = cname;
          csf.line = loc_line(Call->getBeginLoc());
          csf.in_loop = loop_depth > 0;
          csf.realloc_self_assign = true;
          cur_fn_fact->ast_calls.push_back(std::move(csf));
        }
      }
    }
    return true;
  }

  bool VisitCallExpr(CallExpr *Call) {
    if (!cur_fn_fact) return true;
    const FunctionDecl *Callee = Call->getDirectCallee();
    if (!Callee) return true;
    std::string cname = Callee->getNameAsString();
    CallSiteFact csf;
    csf.callee = cname;
    csf.line = loc_line(Call->getBeginLoc());
    csf.in_loop = loop_depth > 0;
    if ((cname == "malloc" && Call->getNumArgs() >= 1 && has_nonconst_mul(Call->getArg(0))) ||
        ((cname == "realloc" || cname == "reallocf" || cname == "aligned_alloc") &&
         Call->getNumArgs() >= 2 && has_nonconst_mul(Call->getArg(1)))) {
      csf.size_arg_has_nonconst_mul = true;
    }
    if ((cname == "memcpy" || cname == "memmove" || cname == "__memcpy_chk" || cname == "__memmove_chk") &&
        Call->getNumArgs() >= 3) {
      csf.const_len = is_const_ast_expr(Call->getArg(2)) ? 1 : 0;
    }
    if ((cname == "carat_scope_spawn" || cname == "carat_par_for") && Call->getNumArgs() >= 3) {
      const Expr *FnArg = Call->getArg(1)->IgnoreParenImpCasts();
      const Expr *CtxArg = Call->getArg(2);
      if (const auto *DRE = dyn_cast<DeclRefExpr>(FnArg)) {
        if (const auto *CbFD = dyn_cast<FunctionDecl>(DRE->getDecl())) {
          CallbackArgFact cbf;
          cbf.fn = CbFD->getNameAsString();
          // Last param of carat_job_fn(void*) or carat_index_fn(size_t, void*)
          if (CbFD->getNumParams() >= 1) {
            const ParmVarDecl *LastP = CbFD->getParamDecl(CbFD->getNumParams() - 1);
            cbf.fn_param_type = make_type_ref(LastP->getType(), Ctx);
          }
          cbf.ctx_arg_type = make_type_ref(CtxArg->IgnoreParenImpCasts()->getType(), Ctx);
          csf.callback_args.push_back(std::move(cbf));
        }
      }
    }
    cur_fn_fact->ast_calls.push_back(std::move(csf));
    return true;
  }

  bool VisitStaticAssertDecl(StaticAssertDecl *SAD) {
    if (g_facts.header_file.empty()) return true;
    std::string f = loc_file(SAD->getLocation());
    if (f != g_facts.header_file) return true;
    if (const auto *SL = dyn_cast_or_null<StringLiteral>(SAD->getMessage())) {
      std::string msg = SL->getString().str();
      const std::string pfx = "carat:floor:";
      if (msg.rfind(pfx, 0) == 0) g_facts.evidence_floor = msg.substr(pfx.size());
    }
    return true;
  }
};

// ---- ASTConsumer ----
class CaratASTConsumer : public ASTConsumer {
  CompilerInstance &CI;

public:
  CaratASTConsumer(CompilerInstance &ci) : CI(ci) {}

  void HandleTranslationUnit(ASTContext &Ctx) override {
    reset_ptr_ids();
    CaratASTVisitor V(Ctx);
    V.TraverseDecl(Ctx.getTranslationUnitDecl());

    // Build datum items + datumHash if header exists
    if (!g_facts.header_file.empty()) {
      SourceManager &SM = Ctx.getSourceManager();
      unsigned anon = 0;
      std::map<std::string, std::string> items;
      for (Decl *D : Ctx.getTranslationUnitDecl()->decls()) {
        if (D->isImplicit()) continue;
        PresumedLoc PL = SM.getPresumedLoc(SM.getExpansionLoc(D->getBeginLoc()));
        std::string f = PL.isValid() ? norm_path(PL.getFilename()) : "";
        bool is_mine = (f == g_facts.header_file);
        if (!is_mine && isa<StaticAssertDecl>(D)) {
          PresumedLoc ML = SM.getPresumedLoc(SM.getSpellingLoc(D->getLocation()));
          if (ML.isValid() && norm_path(ML.getFilename()) == g_facts.header_file) is_mine = true;
        }
        if (!is_mine) continue;

        std::string dump;
        llvm::raw_string_ostream os(dump);
        D->dump(os);
        os.flush();

        std::istringstream iss(dump);
        std::string line;
        std::vector<std::string> canon_lines;
        struct ParenSkip {
          unsigned raw;
          unsigned child_delta;
        };
        std::vector<ParenSkip> paren_stack;
        while (std::getline(iss, line)) {
          if (line.empty()) continue;
          unsigned raw = dump_line_prefix_len(line);
          while (!paren_stack.empty() && raw <= paren_stack.back().raw) paren_stack.pop_back();
          if (is_paren_expr_dump_line(line)) {
            paren_stack.push_back({raw, 0});
            continue;
          }
          unsigned drop = 0;
          for (auto &frame : paren_stack) {
            if (frame.child_delta == 0 && raw > frame.raw) frame.child_delta = raw - frame.raw;
            drop += frame.child_delta;
          }
          const unsigned adj = raw >= drop ? raw - drop : 0;
          canon_lines.push_back(canonicalize_ast_dump_line(line, adj, true));
        }
        std::string kind = D->getDeclKindName();
        kind += "Decl";
        std::string key;
        if (const auto *SAD = dyn_cast<StaticAssertDecl>(D)) {
          if (const auto *SL = dyn_cast_or_null<StringLiteral>(SAD->getMessage())) {
            if (SL->getString().starts_with("carat:floor:"))
              key = items.count("StaticAssertDecl:evidence_floor")
                  ? ("StaticAssertDecl:evidence_floor#" + std::to_string(anon++))
                  : "StaticAssertDecl:evidence_floor";
          }
          if (key.empty()) key = "StaticAssertDecl:#" + std::to_string(anon++);
        } else if (const auto *ND = dyn_cast<NamedDecl>(D)) {
          std::string nm = ND->getNameAsString();
          if (nm.empty()) nm = "#" + std::to_string(anon++);
          key = kind + ":" + nm;
        } else {
          key = kind + ":#" + std::to_string(anon++);
        }
        std::string joined;
        for (size_t i = 0; i < canon_lines.size(); ++i) {
          if (i > 0) joined.push_back('\n');
          joined += canon_lines[i];
        }
        items[key] = joined;
      }
      // Include header macros in datum items
      for (const auto &m : g_facts.macros) {
        if (m.file != g_facts.header_file) continue;
        std::string sig = m.name;
        if (m.is_function_like) {
          sig += "(";
          for (size_t i = 0; i < m.params.size(); ++i) {
            if (i > 0) sig += ",";
            sig += m.params[i];
          }
          if (m.variadic) sig += (m.params.empty() ? "..." : ",...");
          sig += ")";
        }
        items["Macro:" + m.name] = "#define " + sig + " " + m.body;
      }
      std::string all_concat = "[";
      bool first = true;
      for (const auto &[k, c] : items) {
        std::string h = sha256_hex16(c);
        g_facts.datum_items.push_back({k, h, c});
        if (!first) all_concat += ",";
        first = false;
        all_concat += "[\"" + k + "\",\"" + h + "\"]";
      }
      all_concat += "]";
      g_facts.datum_hash = sha256_hex16(all_concat);
    }

    // Compute habit_hash from comment-stripped, whitespace-collapsed tokens of
    // the main file plus every project header it includes.
    {
      std::vector<std::string> files_to_hash = {g_facts.input_file};
      std::set<std::string> seen_h = {g_facts.input_file};
      for (const auto &inc : g_facts.includes) {
        for (const std::string &d : {std::string("include"), std::string("examples"),
                                     fs::path(g_facts.input_file).parent_path().string()}) {
          if (d.empty()) continue;
          fs::path cand = fs::path(d) / inc.target;
          std::string np = norm_path(cand.generic_string());
          if (fs::exists(cand) && seen_h.insert(np).second) files_to_hash.push_back(np);
        }
      }
      std::sort(files_to_hash.begin() + 1, files_to_hash.end());
      std::string tok_stream;
      const LangOptions &LO = CI.getLangOpts();
      for (const auto &fp : files_to_hash) {
        std::ifstream ifs(fp);
        std::ostringstream buf;
        buf << ifs.rdbuf();
        std::string src = buf.str();
        std::unique_ptr<llvm::MemoryBuffer> MB = llvm::MemoryBuffer::getMemBuffer(src);
        Lexer L(SourceLocation(), LO, MB->getBufferStart(), MB->getBufferStart(), MB->getBufferEnd());
        L.SetCommentRetentionState(false);
        Token Tok;
        while (!L.LexFromRawLexer(Tok)) {
          if (Tok.is(tok::eof)) break;
          if (Tok.is(tok::comment)) continue;
          tok_stream.append(MB->getBufferStart() + Tok.getLocation().getRawEncoding(), Tok.getLength());
          tok_stream.push_back(' ');
        }
        tok_stream.push_back('\n');
      }
      g_facts.habit_hash = sha256_hex16(tok_stream);
    }

    g_facts.ast_done = true;
    // If syntax-only (e.g. datum hash/items on a .h) or hard errors occurred, write facts now.
    if (CI.getDiagnostics().hasErrorOccurred() ||
        CI.getFrontendOpts().ProgramAction == frontend::ParseSyntaxOnly)
      write_facts_json();
  }
};

// ---- PluginASTAction ----
class CaratFactsAction : public PluginASTAction {
  std::string out_arg;

protected:
  std::unique_ptr<ASTConsumer> CreateASTConsumer(CompilerInstance &CI, StringRef InFile) override {
    if (!g_facts.ast_done && !g_facts.ir_done) {
      std::string inp = norm_path(InFile.str());
      if (g_facts.input_file != inp) {
        std::string saved_out = out_arg;
        g_facts.reset();
        reset_ptr_ids();
        g_facts.input_file = inp;
        g_facts.module_name = module_name_of(inp);
        g_facts.header_file = header_for(inp);
        g_facts.include_guard = g_facts.header_file.empty();
        g_facts.clang_version = getClangFullVersion();
        g_facts.llvm_version = LLVM_VERSION_STRING;
        if (!saved_out.empty()) g_facts.out_path = saved_out;
        else if (const char *env = std::getenv("CARAT_FACTS_OUT")) g_facts.out_path = env;
        else g_facts.out_path = "build/facts/" + g_facts.module_name + ".facts.json";
      }
    }
    auto *DC = new CaratDiagConsumer(CI.getDiagnostics().takeClient().release(), true, &CI.getDiagnostics());
    DC->setSourceManager(&CI.getSourceManager());
    CI.getDiagnostics().setClient(DC, true);
    CI.getPreprocessor().addPPCallbacks(std::make_unique<CaratPPCallbacks>(CI.getPreprocessor()));
    return std::make_unique<CaratASTConsumer>(CI);
  }

  bool ParseArgs(const CompilerInstance &, const std::vector<std::string> &args) override {
    for (const auto &a : args) {
      if (a.rfind("out=", 0) == 0) out_arg = a.substr(4);
    }
    return true;
  }

  PluginASTAction::ActionType getActionType() override { return AddBeforeMainAction; }
};

// ---- LLVM IR Pass (same .dylib) ----
static void collect_global_refs(const llvm::Constant *C, std::set<std::string> &out,
                                  std::set<const llvm::Constant *> &seen) {
  if (!C || !seen.insert(C).second) return;
  if (const auto *F = llvm::dyn_cast<llvm::Function>(C)) {
    StringRef nm = F->getName();
    if (!nm.starts_with("llvm.") && !nm.starts_with(".str")) out.insert(nm.str());
    return;
  }
  if (const auto *GV = llvm::dyn_cast<llvm::GlobalVariable>(C)) {
    if (GV->hasInitializer()) collect_global_refs(GV->getInitializer(), out, seen);
    return;
  }
  for (unsigned i = 0; i < C->getNumOperands(); ++i) {
    if (const auto *Sub = llvm::dyn_cast<llvm::Constant>(C->getOperand(i)))
      collect_global_refs(Sub, out, seen);
  }
}

struct CaratIRPass : public llvm::PassInfoMixin<CaratIRPass> {
  llvm::PreservedAnalyses run(llvm::Module &M, llvm::ModuleAnalysisManager &) {
    // Expand file-scope global fn_refs
    for (const auto &GV : M.globals()) {
      std::string gname = GV.getName().str();
      if (gname.rfind(".str", 0) == 0 || gname.rfind("llvm.", 0) == 0) continue;
      if (GV.hasInitializer()) {
        std::set<std::string> refs;
        std::set<const llvm::Constant *> seen;
        collect_global_refs(GV.getInitializer(), refs, seen);
        if (g_facts.globals.count(gname)) {
          g_facts.globals[gname].fn_refs.insert(refs.begin(), refs.end());
        }
      }
    }

    for (const auto &F : M) {
      if (F.isDeclaration()) continue;
      std::string fname = F.getName().str();
      bool internal = F.hasLocalLinkage();
      std::string key = internal ? (g_facts.module_name + "::" + fname) : fname;
      if (!g_facts.functions.count(key)) continue;
      FnFact &ff = g_facts.functions[key];
      ff.name = fname;
      ff.key = key;
      ff.linkage = internal ? "internal" : "external";
      ff.defined = true;
      if (ff.file.empty()) ff.file = g_facts.input_file;

      for (const auto &BB : F) {
        for (const auto &I : BB) {
          if (const auto *AI = llvm::dyn_cast<llvm::AllocaInst>(&I)) {
            if (!AI->isStaticAlloca()) ff.dyn_stack_allocs++;
          }
          if (const auto *RMW = llvm::dyn_cast<llvm::AtomicRMWInst>(&I)) {
            AtomicOpFact a;
            a.op = "rmw";
            a.ordering = ordering_name(RMW->getOrdering());
            ff.atomic_ops.push_back(std::move(a));
            ff.atomics++;
          } else if (const auto *CX = llvm::dyn_cast<llvm::AtomicCmpXchgInst>(&I)) {
            AtomicOpFact a;
            a.op = "cmpxchg";
            a.ordering = ordering_name(CX->getSuccessOrdering());
            a.has_failure = true;
            a.failure_ordering = ordering_name(CX->getFailureOrdering());
            ff.atomic_ops.push_back(std::move(a));
            ff.atomics++;
          } else if (const auto *FI = llvm::dyn_cast<llvm::FenceInst>(&I)) {
            AtomicOpFact a;
            a.op = "fence";
            a.ordering = ordering_name(FI->getOrdering());
            ff.atomic_ops.push_back(std::move(a));
            ff.atomics++;
          } else if (const auto *LI = llvm::dyn_cast<llvm::LoadInst>(&I)) {
            if (LI->isAtomic()) {
              AtomicOpFact a;
              a.op = "load";
              a.ordering = ordering_name(LI->getOrdering());
              ff.atomic_ops.push_back(std::move(a));
              ff.atomics++;
            }
          } else if (const auto *SI = llvm::dyn_cast<llvm::StoreInst>(&I)) {
            if (SI->isAtomic()) {
              AtomicOpFact a;
              a.op = "store";
              a.ordering = ordering_name(SI->getOrdering());
              ff.atomic_ops.push_back(std::move(a));
              ff.atomics++;
            }
          }

          if (const auto *CB = llvm::dyn_cast<llvm::CallBase>(&I)) {
            if (CB->isInlineAsm()) { ff.inline_asm++; continue; }
            const llvm::Function *Callee = CB->getCalledFunction();
            if (!Callee) {
              ff.indirect_calls++;
            } else {
              StringRef cn = Callee->getName();
              if (cn == "llvm.ubsantrap" || cn == "llvm.trap") {
                ff.trap_sites++;
              } else if (cn.starts_with("llvm.memcpy") || cn.starts_with("llvm.memmove")) {
                if (CB->arg_size() >= 3 && !llvm::isa<llvm::ConstantInt>(CB->getArgOperand(2)))
                  ff.variable_copies++;
              } else if (cn == "memcpy" || cn == "memmove" || cn == "__memcpy_chk" || cn == "__memmove_chk") {
                if (CB->arg_size() >= 3 && !llvm::isa<llvm::ConstantInt>(CB->getArgOperand(2)))
                  ff.variable_copies++;
                ff.ir_calls.insert(cn.str());
              } else if (!cn.starts_with("llvm.")) {
                ff.ir_calls.insert(cn.str());
              }
            }
            for (const auto &Arg : CB->args()) {
              if (const auto *C = llvm::dyn_cast<llvm::Constant>(Arg.get())) {
                std::set<const llvm::Constant *> seen;
                collect_global_refs(C, ff.fn_refs, seen);
              }
            }
          } else {
            for (const auto &Op : I.operands()) {
              if (const auto *C = llvm::dyn_cast<llvm::Constant>(Op.get())) {
                std::set<const llvm::Constant *> seen;
                collect_global_refs(C, ff.fn_refs, seen);
              }
            }
          }
        }
      }
    }

    g_facts.ir_done = true;
    write_facts_json();
    return llvm::PreservedAnalyses::all();
  }
};

} // namespace

static FrontendPluginRegistry::Add<CaratFactsAction>
    X("carat-facts", "Emit carat.facts/1 JSON facts for Carat");

extern "C" LLVM_ATTRIBUTE_WEAK ::llvm::PassPluginLibraryInfo llvmGetPassPluginInfo() {
  return {LLVM_PLUGIN_API_VERSION, "CaratIRPass", LLVM_VERSION_STRING,
          [](llvm::PassBuilder &PB) {
            PB.registerPipelineStartEPCallback(
                [](llvm::ModulePassManager &MPM, llvm::OptimizationLevel) {
                  MPM.addPass(CaratIRPass());
                });
          }};
}
