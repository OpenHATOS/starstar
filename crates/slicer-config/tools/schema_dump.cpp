#include <fstream>
#include <iostream>
#include <string>

#include <nlohmann/json.hpp>

#include "libslic3r/libslic3r.h"
#include "libslic3r/Config.hpp"
#include "libslic3r/PrintConfig.hpp"

using nlohmann::json;
using namespace Slic3r;

static const char *type_name(ConfigOptionType type) {
    switch (type) {
        case coFloat: return "float";
        case coFloats: return "floats";
        case coInt: return "int";
        case coInts: return "ints";
        case coString: return "string";
        case coStrings: return "strings";
        case coPercent: return "percent";
        case coPercents: return "percents";
        case coFloatOrPercent: return "float_or_percent";
        case coFloatsOrPercents: return "floats_or_percents";
        case coPoint: return "point";
        case coPoints: return "points";
        case coPoint3: return "point3";
        case coBool: return "bool";
        case coBools: return "bools";
        case coEnum: return "enum";
        case coEnums: return "enums";
        case coNone: return "none";
        default: return "unknown";
    }
}

int main(int argc, char **argv) {
    json out = json::array();
    for (const auto &kv : print_config_def.options) {
        const std::string &key = kv.first;
        const ConfigOptionDef &def = kv.second;
        json j;
        j["key"] = key;
        j["type"] = type_name(def.type);
        j["nullable"] = def.nullable;
        j["default"] = def.default_value ? def.default_value->serialize() : "";
        j["cli"] = def.cli;
        j["min"] = def.min;
        j["max"] = def.max;
        j["gui_type"] = static_cast<int>(def.gui_type);
        if (def.enum_def) {
            json values = json::array();
            for (const std::string &v : def.enum_def->values()) values.push_back(v);
            j["enum_values"] = values;
            json labels = json::array();
            for (const std::string &v : def.enum_def->labels()) labels.push_back(v);
            j["enum_labels"] = labels;
        }
        out.push_back(std::move(j));
    }
    if (argc > 1) {
        std::ofstream f(argv[1]);
        f << out.dump(1) << std::endl;
        if (! f.good()) {
            std::cerr << "cannot write " << argv[1] << std::endl;
            return 1;
        }
    } else {
        std::cout << out.dump(1) << std::endl;
    }
    return 0;
}
