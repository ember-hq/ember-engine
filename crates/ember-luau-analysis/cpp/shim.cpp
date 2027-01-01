// A C interface over Luau's Frontend, for one editor (ADR-162).
// Results are text: records ended by \x1e, fields parted by \x1f.
// No exception may cross into Rust.

#include "Luau/Ast.h"
#include "Luau/AstQuery.h"
#include "Luau/Autocomplete.h"
#include "Luau/BuiltinDefinitions.h"
#include "Luau/Config.h"
#include "Luau/ConfigResolver.h"
#include "Luau/Error.h"
#include "Luau/FileResolver.h"
#include "Luau/Frontend.h"
#include "Luau/Module.h"
#include "Luau/Scope.h"
#include "Luau/ToString.h"
#include "Luau/Type.h"
#include "Luau/TypeArena.h"

#include <cstring>
#include <memory>
#include <string>
#include <unordered_map>

namespace
{

struct Files : Luau::FileResolver
{
    std::unordered_map<std::string, std::string> files;

    std::optional<Luau::SourceCode> readSource(const Luau::ModuleName& name) override
    {
        auto it = files.find(name);
        if (it == files.end())
            return std::nullopt;
        return Luau::SourceCode{it->second, Luau::SourceCode::Module};
    }

    // `require("scripts/util")`: a path in the game, as the engine takes it.
    std::optional<Luau::ModuleInfo> resolveModule(const Luau::ModuleInfo*, Luau::AstExpr* node, const Luau::TypeCheckLimits&) override
    {
        if (auto expr = node->as<Luau::AstExprConstantString>())
        {
            std::string path(expr->value.data, expr->value.size);
            if (files.count(path))
                return Luau::ModuleInfo{path};
            if (files.count(path + ".luau"))
                return Luau::ModuleInfo{path + ".luau"};
        }
        return std::nullopt;
    }
};

struct Configs : Luau::ConfigResolver
{
    Luau::Config config;

    const Luau::Config& getConfig(const Luau::ModuleName&, const Luau::TypeCheckLimits&) const override
    {
        return config;
    }
};

// The engine calls a script's `ready` or `process` by name, so a function
// nothing else calls is not a mistake.
Luau::Config engineConfig()
{
    Luau::Config config;
    config.mode = Luau::Mode::Nonstrict;
    config.enabledLint.disableWarning(Luau::LintWarning::Code_FunctionUnused);
    return config;
}

struct Checker
{
    Files files;
    Configs configs;
    std::unique_ptr<Luau::Frontend> frontend;
    std::string out;

    Checker()
    {
        configs.config = engineConfig();
        Luau::FrontendOptions options;
        options.retainFullTypeGraphs = true;
        options.runLintChecks = true;
        frontend = std::make_unique<Luau::Frontend>(Luau::SolverMode::Old, &files, &configs, options);
        Luau::registerBuiltinGlobals(*frontend, frontend->globals);
        Luau::registerBuiltinGlobals(*frontend, frontend->globalsForAutocomplete, true);
    }

    Luau::Position position(unsigned line, unsigned column)
    {
        return Luau::Position{line, column};
    }
};

void field(std::string& out, const std::string& text)
{
    for (char c : text)
        out += (c == '\x1e' || c == '\x1f') ? ' ' : c;
    out += '\x1f';
}

void problem(std::string& out, const std::string& module, const Luau::Location& at, const char* severity, const std::string& code, const std::string& message)
{
    field(out, module);
    field(out, std::to_string(at.begin.line));
    field(out, std::to_string(at.begin.column));
    field(out, std::to_string(at.end.line));
    field(out, std::to_string(at.end.column));
    field(out, severity);
    field(out, code);
    field(out, message);
    out += '\x1e';
}

// Lua scripts add fields to their own tables as they go and test for nil
// in ways no checker follows. Without `--!strict`, only what would break
// the game is an error.
enum class Weight
{
    Error,
    Warning,
    Silent,
};

bool ownTable(Luau::TypeId type)
{
    const auto* table = Luau::get<Luau::TableType>(Luau::follow(type));
    if (const auto* meta = Luau::get<Luau::MetatableType>(Luau::follow(type)))
        table = Luau::get<Luau::TableType>(Luau::follow(meta->table));
    if (!table)
        return false;
    const std::string& from = table->definitionModuleName;
    return from.empty() || from[0] != '@';
}

Weight weigh(const Luau::TypeError& e)
{
    if (Luau::get_if<Luau::SyntaxError>(&e.data) || Luau::get_if<Luau::UnknownSymbol>(&e.data))
        return Weight::Error;
    if (const auto* unknown = Luau::get_if<Luau::UnknownProperty>(&e.data))
        return ownTable(unknown->table) ? Weight::Silent : Weight::Error;
    if (const auto* extend = Luau::get_if<Luau::CannotExtendTable>(&e.data))
        return ownTable(extend->tableType) ? Weight::Silent : Weight::Error;
    if (Luau::get_if<Luau::OptionalValueAccess>(&e.data))
        return Weight::Silent;
    if (const auto* mismatch = Luau::get_if<Luau::TypeMismatch>(&e.data))
    {
        if (Luau::isOptional(mismatch->givenType))
            return Weight::Silent;
        // A number where a string goes, a string where a vector goes.
        const auto* wanted = Luau::get<Luau::PrimitiveType>(Luau::follow(mismatch->wantedType));
        const Luau::TypeId given = Luau::follow(mismatch->givenType);
        if (wanted && (Luau::get<Luau::PrimitiveType>(given) || Luau::get<Luau::SingletonType>(given)))
            return Weight::Error;
    }
    return Weight::Warning;
}

// The source at a location of one line.
std::string written(const std::string& source, const Luau::Location& at)
{
    if (at.begin.line != at.end.line || at.end.column <= at.begin.column)
        return {};
    size_t start = 0;
    for (unsigned line = 0; line < at.begin.line; ++line)
    {
        start = source.find('\n', start);
        if (start == std::string::npos)
            return {};
        ++start;
    }
    if (start + at.end.column > source.size())
        return {};
    return source.substr(start + at.begin.column, at.end.column - at.begin.column);
}

template<typename F>
const char* guarded(Checker* c, F f)
{
    c->out.clear();
    try
    {
        f();
    }
    catch (const std::exception& e)
    {
        c->out.clear();
        problem(c->out, "", Luau::Location{}, "error", "CheckerError", e.what());
    }
    catch (...)
    {
        c->out.clear();
        problem(c->out, "", Luau::Location{}, "error", "CheckerError", "the checker failed");
    }
    return c->out.c_str();
}

} // namespace

extern "C"
{

Checker* ela_new()
{
    try
    {
        return new Checker();
    }
    catch (...)
    {
        return nullptr;
    }
}

void ela_free(Checker* c)
{
    delete c;
}

// The engine's declarations. Returns "" or what is wrong in them.
const char* ela_define(Checker* c, const char* source, size_t len)
{
    return guarded(
        c,
        [&]
        {
            std::string_view text(source, len);
            for (bool completion : {false, true})
            {
                Luau::GlobalTypes& globals = completion ? c->frontend->globalsForAutocomplete : c->frontend->globals;
                Luau::unfreeze(globals.globalTypes);
                auto result = c->frontend->loadDefinitionFile(globals, globals.globalScope, text, "@ember", true, completion);
                Luau::freeze(globals.globalTypes);
                if (!result.success)
                {
                    for (const auto& e : result.parseResult.errors)
                        c->out += std::to_string(e.getLocation().begin.line + 1) + ": " + e.getMessage() + "\n";
                    if (result.module)
                        for (const auto& e : result.module->errors)
                            c->out += std::to_string(e.location.begin.line + 1) + ": " + Luau::toString(e) + "\n";
                    return;
                }
            }
        }
    );
}

// The game's `.luaurc`. Returns "" or what is wrong in it.
const char* ela_config(Checker* c, const char* source, size_t len)
{
    return guarded(
        c,
        [&]
        {
            Luau::Config config = engineConfig();
            if (auto error = Luau::parseConfig(std::string(source, len), config, Luau::ConfigOptions{}))
                c->out = *error;
            else
                c->configs.config = config;
        }
    );
}

void ela_set(Checker* c, const char* name, const char* source, size_t len)
{
    try
    {
        c->files.files[name] = std::string(source, len);
        c->frontend->markDirty(name);
    }
    catch (...)
    {
    }
}

const char* ela_check(Checker* c, const char* name)
{
    return guarded(
        c,
        [&]
        {
            Luau::CheckResult result = c->frontend->check(name);
            Luau::SourceModule* source = c->frontend->getSourceModule(name);
            Luau::Mode mode = source && source->mode ? *source->mode : c->configs.config.mode;
            for (const Luau::TypeError& e : result.errors)
            {
                Weight weight = mode == Luau::Mode::Strict ? Weight::Error : weigh(e);
                if (weight == Weight::Silent)
                    continue;
                const char* severity = weight == Weight::Error ? "error" : "warning";
                if (const auto* syntax = Luau::get_if<Luau::SyntaxError>(&e.data))
                    problem(c->out, e.moduleName, e.location, severity, "SyntaxError", syntax->message);
                else
                {
                    std::string message = Luau::toString(e, Luau::TypeErrorToStringOptions{&c->files});
                    // Not the whole of `input`, to say what it lacks.
                    if (Luau::get_if<Luau::UnknownProperty>(&e.data))
                    {
                        std::string there = written(c->files.files[e.moduleName], e.location);
                        if (!there.empty())
                            message = "`" + there + "` does not exist";
                    }
                    problem(c->out, e.moduleName, e.location, severity, "TypeError", message);
                }
            }
            for (const Luau::LintWarning& w : result.lintResult.errors)
                problem(c->out, name, w.location, "error", Luau::LintWarning::getName(w.code), w.text);
            for (const Luau::LintWarning& w : result.lintResult.warnings)
                problem(c->out, name, w.location, "warning", Luau::LintWarning::getName(w.code), w.text);
        }
    );
}

// Records: name, type.
const char* ela_complete(Checker* c, const char* name, unsigned line, unsigned column)
{
    return guarded(
        c,
        [&]
        {
            Luau::FrontendOptions options;
            options.retainFullTypeGraphs = true;
            options.forAutocomplete = true;
            c->frontend->check(name, options);
            auto result = Luau::autocomplete(
                *c->frontend,
                name,
                c->position(line, column),
                [](std::string, std::optional<const Luau::ExternType*>, std::optional<std::string>) -> std::optional<Luau::AutocompleteEntryMap>
                {
                    return std::nullopt;
                }
            );
            for (const auto& [entry, info] : result.entryMap)
            {
                field(c->out, entry);
                field(c->out, info.type ? Luau::toString(*info.type) : std::string());
                c->out += '\x1e';
            }
        }
    );
}

// The type of what is there, or "".
const char* ela_hover(Checker* c, const char* name, unsigned line, unsigned column)
{
    return guarded(
        c,
        [&]
        {
            // Inferred as completion infers: a non-strict check calls
            // most locals `any`.
            Luau::FrontendOptions options;
            options.retainFullTypeGraphs = true;
            options.forAutocomplete = true;
            c->frontend->check(name, options);
            Luau::SourceModule* source = c->frontend->getSourceModule(name);
            Luau::ModulePtr module = c->frontend->moduleResolverForAutocomplete.getModule(name);
            if (!source || !module)
                return;
            Luau::Position at = c->position(line, column);
            Luau::ExprOrLocal there = Luau::findExprOrLocalAtPosition(*source, at);
            if (Luau::AstLocal* local = there.getLocal())
            {
                // A name where it is declared is no expression.
                for (const auto& [location, scope] : module->scopes)
                {
                    auto binding = scope->bindings.find(Luau::Symbol(local));
                    if (binding != scope->bindings.end())
                    {
                        c->out = Luau::toString(binding->second.typeId);
                        return;
                    }
                }
            }
            if (auto type = Luau::findTypeAtPosition(*module, *source, at))
                c->out = Luau::toString(*type);
        }
    );
}
}
