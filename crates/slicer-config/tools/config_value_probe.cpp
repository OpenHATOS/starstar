#include <iostream>
#include <sstream>
#include <string>
#include <vector>
#include <nlohmann/json.hpp>
#include "libslic3r/Config.hpp"
#include "libslic3r/PrintConfig.hpp"
using namespace Slic3r;
using nlohmann::json;

int main() {
    json out = json::array();
    std::string line;
    while (std::getline(std::cin, line)) {
        const auto tab = line.find('\t');
        if (tab == std::string::npos) continue;
        const std::string key = line.substr(0, tab);
        const std::string input = line.substr(tab + 1);
        const ConfigOptionDef *def = print_config_def.get(key);
        json rec;
        rec["key"] = key;
        rec["input"] = input;
        if (!def) {
            rec["ok"] = false;
            rec["error"] = "unknown option";
            out.push_back(rec);
            continue;
        }
        std::unique_ptr<ConfigOption> opt(def->create_empty_option());
        try {
            bool ok = opt->deserialize(input);
            rec["ok"] = ok;
            if (ok) rec["output"] = opt->serialize();
            else rec["error"] = "deserialize failed";
        } catch (const std::exception &e) {
            rec["ok"] = false;
            rec["error"] = e.what();
        }
        out.push_back(rec);
    }
    std::cout << out.dump(1) << std::endl;
    return 0;
}
