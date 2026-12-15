#include <algorithm>
#include <cctype>
#include <cstdio>
#include <cstdlib>
#include <fstream>
#include <iostream>
#include <string>
#include <unordered_map>
#include <vector>

#include <nlohmann/json.hpp>

#include "libslic3r/libslic3r.h"
#include "libslic3r/Point.hpp"
#include "libslic3r/Polygon.hpp"
#include "libslic3r/ExPolygon.hpp"
#include "libslic3r/ClipperUtils.hpp"
#include "libslic3r/TriangleMesh.hpp"
#include "libslic3r/TriangleMeshSlicer.hpp"
#include "libslic3r/Geometry/Voronoi.hpp"
#include "libslic3r/Arachne/WallToolPaths.hpp"
#include "libslic3r/Fill/FillBase.hpp"
#include "libslic3r/Fill/FillAdaptive.hpp"
#include "libslic3r/Fill/FillLightning.hpp"
#include "libslic3r/Layer.hpp"
#include "libslic3r/LayerRegion.hpp"
#include "libslic3r/Model.hpp"
#include "libslic3r/Print.hpp"
#include "libslic3r/Surface.hpp"
#include "libslic3r/Format/STL.hpp"
#include "libslic3r/Format/OBJ.hpp"
#include "admesh/stl.h"

using nlohmann::json;
using namespace Slic3r;

static Point to_point(const json &j) { return Point::new_scale(j[0].get<double>(), j[1].get<double>()); }
static Polygon to_polygon(const json &j) {
    Polygon p;
    for (const auto &pt : j) p.points.emplace_back(to_point(pt));
    return p;
}
static json polygon_json(const Polygon &p) {
    json pts = json::array();
    for (const Point &pt : p.points) pts.push_back({pt.x(), pt.y()});
    return pts;
}
static json polygons_json(const Polygons &ps) {
    json a = json::array();
    for (const Polygon &p : ps) a.push_back(polygon_json(p));
    return a;
}
static json expolygons_json(const ExPolygons &es) {
    json a = json::array();
    for (const ExPolygon &e : es) a.push_back({{"contour", polygon_json(e.contour)}, {"holes", polygons_json(e.holes)}});
    return a;
}

static json clipper_offset(const json &req) {
    Polygons polygons;
    for (const auto &p : req.at("polygons")) polygons.emplace_back(to_polygon(p));
    const float delta = req.value("delta", 0.f);
    const auto join = static_cast<ClipperLib::JoinType>(req.value("join", 0));
    const double miter = req.value("miter", 2.0);
    return {{"polygons", polygons_json(offset(polygons, delta, join, miter))}};
}

static json clipper_boolean(const json &req) {
    Polygons subject;
    for (const auto &p : req.at("subject")) subject.emplace_back(to_polygon(p));
    Polygons clip;
    for (const auto &p : req.at("clip")) clip.emplace_back(to_polygon(p));
    const std::string op = req.at("op");
    if (op == "union")
        return {{"expolygons", expolygons_json(union_ex(subject, clip))}};
    if (op == "intersection")
        return {{"polygons", polygons_json(intersection(subject, clip))}};
    if (op == "difference")
        return {{"polygons", polygons_json(diff(subject, clip))}};
    throw std::runtime_error("unknown boolean op");
}

static json slice(const json &req) {
    indexed_triangle_set its;
    for (const auto &v : req.at("vertices")) its.vertices.emplace_back(v[0].get<float>(), v[1].get<float>(), v[2].get<float>());
    for (const auto &f : req.at("indices")) its.indices.emplace_back(f[0].get<int>(), f[1].get<int>(), f[2].get<int>());
    MeshSlicingParams params;
    params.mode = static_cast<MeshSlicingParams::SlicingMode>(req.value("mode", 0));
    const float z = req.at("z").get<float>();
    return {{"polygons", polygons_json(slice_mesh(its, z, params))}};
}

static json voronoi(const json &req) {
    using VD = Geometry::VoronoiDiagram;
    std::vector<boost::polygon::point_data<double>> points;
    for (const auto &p : req.at("points")) points.emplace_back(p[0].get<double>(), p[1].get<double>());
    VD vd;
    vd.construct_voronoi(points.begin(), points.end());
    json cells = json::array();
    for (const auto &cell : vd.cells()) {
        json edges = json::array();
        const auto *edge = cell.incident_edge();
        if (edge) {
            do {
                if (edge->is_finite() && edge->vertex0() && edge->vertex1()) {
                    json e = json::array();
                    e.push_back(edge->vertex0()->x());
                    e.push_back(edge->vertex0()->y());
                    e.push_back(edge->vertex1()->x());
                    e.push_back(edge->vertex1()->y());
                    edges.push_back(std::move(e));
                }
                edge = edge->next();
            } while (edge != cell.incident_edge());
        }
        json c = json::object();
        c["source"] = cell.source_index();
        c["edges"] = std::move(edges);
        cells.push_back(std::move(c));
    }
    return {{"cells", cells}};
}

static json arachne_walls(const json &req) {
    Polygons outline;
    for (const auto &p : req.at("polygons"))
        outline.emplace_back(to_polygon(p));
    const auto &config = FullPrintConfig::defaults();
    const double width = req.value("width", 0.45);
    const double inner_width = req.value("inner_width", width);
    Arachne::WallToolPaths generator(
        outline, scale_(width), scale_(inner_width),
        req.value("walls", size_t(2)), scale_(req.value("inset", 0.0)),
        req.value("layer_height", 0.2), config, config);
    json groups = json::array();
    for (const auto &group : generator.getToolPaths()) {
        json lines = json::array();
        for (const auto &line : group) {
            json junctions = json::array();
            for (const auto &junction : line.junctions)
                junctions.push_back({{"x", junction.p.x()}, {"y", junction.p.y()},
                                     {"width", junction.w}, {"perimeter_index", junction.perimeter_index}});
            lines.push_back({{"inset", line.inset_idx}, {"odd", line.is_odd},
                             {"closed", line.is_closed}, {"junctions", std::move(junctions)}});
        }
        groups.push_back(std::move(lines));
    }
    return {{"walls", std::move(groups)}, {"inner_contour", polygons_json(generator.getInnerContour())}};
}

static indexed_triangle_set mesh_from_json(const json &mesh) {
    indexed_triangle_set result;
    for (const auto &v : mesh.at("vertices"))
        result.vertices.emplace_back(v[0].get<float>(), v[1].get<float>(), v[2].get<float>());
    for (const auto &f : mesh.at("indices"))
        result.indices.emplace_back(f[0].get<int>(), f[1].get<int>(), f[2].get<int>());
    return result;
}

static json polylines_json(const Polylines &polylines) {
    json paths = json::array();
    for (const auto &path : polylines) {
        json points = json::array();
        for (const auto &point : path.points)
            points.push_back({point.x(), point.y()});
        paths.push_back(std::move(points));
    }
    return paths;
}

static json lightning_pattern(const json &req) {
    Model model;
    ModelObject *object = model.add_object();
    object->add_volume(TriangleMesh(mesh_from_json(req.at("mesh"))));
    object->add_instance();
    object->ensure_on_bed();
    DynamicPrintConfig config = DynamicPrintConfig::full_print_config();
    config.set_deserialize_strict({
        {"fill_pattern", "lightning"},
        {"fill_density", std::to_string(req.value("density", 0.2) * 100.) + "%"},
        {"layer_height", req.value("layer_height", 0.2)},
        {"first_layer_height", req.value("layer_height", 0.2)}
    });
    Print print;
    print.auto_assign_extruders(object);
    print.apply(model, config);
    print.set_status_silent();
    print.process();
    const PrintObject &printed = *print.objects().front();
    const size_t layer_id = req.value("layer_id", size_t(1));
    if (layer_id >= printed.layers().size())
        throw std::runtime_error("layer_id exceeds mesh layer count");
    auto generator = FillLightning::build_generator(printed, req.value("density", 0.2) * 100., [] {});
    std::unique_ptr<Fill> fill(Fill::new_from_type("lightning"));
    static_cast<FillLightning::Filler *>(fill.get())->generator = generator.get();
    fill->layer_id = layer_id;
    fill->spacing = req.value("spacing", 0.45);
    fill->angle = req.value("angle", 0.0f);
    fill->z = printed.get_layer(layer_id)->print_z;
    FillParams params;
    params.density = req.value("density", 0.2f);
    params.anchor_length_max = req.value("anchor_length_max", 1000.0f);
    json paths = json::array();
    for (const LayerRegion *region : printed.get_layer(layer_id)->regions())
        for (const Surface &surface : region->fill_surfaces())
            if (surface.surface_type == stInternal) {
                fill->set_bounding_box(get_extents(surface.expolygon));
                for (auto &path : polylines_json(fill->fill_surface(&surface, params)))
                    paths.push_back(std::move(path));
            }
    return {{"paths", std::move(paths)}};
}

static json fill_pattern(const json &req) {
    const double density = req.value("density", 0.2);
    if (density <= 0.0 || density > 1.0 || req.value("spacing", 0.45) <= 0.0)
        throw std::runtime_error("density must be in (0, 1] and spacing must be positive");
    const std::string pattern = req.at("pattern");
    if (pattern == "lightning")
        return lightning_pattern(req);
    std::unique_ptr<Fill> fill(Fill::new_from_type(pattern));
    if (!fill)
        throw std::runtime_error("unknown fill pattern: " + pattern);
    FillAdaptive::OctreePtr octree;
    if (pattern == "adaptivecubic" || pattern == "supportcubic") {
        indexed_triangle_set mesh = mesh_from_json(req.at("mesh"));
        const Eigen::Matrix<double, 3, 3, Eigen::DontAlign> rotation =
            FillAdaptive::transform_to_octree().toRotationMatrix();
        its_transform(mesh, rotation, true);
        std::vector<Vec3d> overhangs;
        if (req.contains("overhangs"))
            for (const auto &v : req.at("overhangs"))
                overhangs.emplace_back(rotation * Vec3d(v[0].get<double>(), v[1].get<double>(), v[2].get<double>()));
        octree = FillAdaptive::build_octree(mesh, overhangs,
            req.value("spacing", 0.45) / (req.value("density", 0.2) * 0.333333333f),
            pattern == "supportcubic");
        fill->adapt_fill_octree = octree.get();
    }
    ExPolygon area;
    area.contour = to_polygon(req.at("contour"));
    if (req.contains("holes"))
        for (const auto &hole : req.at("holes"))
            area.holes.emplace_back(to_polygon(hole));
    Surface surface(stInternal, std::move(area));
    const auto &config = FullPrintConfig::defaults();
    fill->print_config = &config;
    fill->print_object_config = &config;
    fill->set_bounding_box(get_extents(surface.expolygon.contour));
    fill->spacing = req.value("spacing", 0.45);
    fill->angle = req.value("angle", 0.0f);
    fill->z = req.value("z", 0.2);
    fill->layer_id = req.value("layer_id", size_t(0));
    FillParams params;
    params.density = req.value("density", 0.2f);
    params.anchor_length = req.value("anchor_length", 1000.0f);
    params.anchor_length_max = req.value("anchor_length_max", 1000.0f);
    params.layer_height = req.value("layer_height", 0.2);
    params.dont_adjust = req.value("dont_adjust", true);
    if (req.value("use_arachne", false)) {
        if (pattern != "concentric")
            throw std::runtime_error("variable-width fill is only available for concentric");
        params.use_arachne = true;
        json paths = json::array();
        for (const auto &path : fill->fill_surface_arachne(&surface, params)) {
            json points = json::array();
            for (const auto &point : path.points)
                points.push_back({point.x(), point.y()});
            paths.push_back({{"points", std::move(points)}, {"widths", path.width},
                             {"endpoints", {path.endpoints.first, path.endpoints.second}}});
        }
        return {{"paths", std::move(paths)}};
    }
    return {{"paths", polylines_json(fill->fill_surface(&surface, params))}};
}

static std::string resolve_model_path(const std::string &path) {
    if (!path.empty() && path[0] != '/') {
        if (const char *base = std::getenv("ORACLE_MODELS_DIR")) {
            if (*base)
                return std::string(base) + "/" + path;
        }
    }
    return path;
}

static bool has_ext_ci(const std::string &path, const std::string &ext) {
    if (path.size() < ext.size())
        return false;
    const size_t off = path.size() - ext.size();
    for (size_t i = 0; i < ext.size(); ++i) {
        if (std::tolower(static_cast<unsigned char>(path[off + i])) !=
            std::tolower(static_cast<unsigned char>(ext[i])))
            return false;
    }
    return true;
}

static TriangleMesh load_model_mesh(const std::string &raw_path) {
    const std::string path = resolve_model_path(raw_path);
    Model model;
    bool ok = false;
    if (has_ext_ci(path, ".stl"))
        ok = load_stl(path.c_str(), &model);
    else if (has_ext_ci(path, ".obj"))
        ok = load_obj(path.c_str(), &model);
    else
        throw std::runtime_error("unsupported model extension: " + path);
    if (!ok || model.objects.empty() || model.objects.front()->volumes.empty())
        throw std::runtime_error("failed to load model: " + path);
    return model.objects.front()->volumes.front()->mesh();
}

static json nth_element_items(const json &req) {
    struct Item { double key; int id; };
    std::vector<Item> items;
    for (const auto &it : req.at("items"))
        items.push_back({it.at("key").get<double>(), it.at("id").get<int>()});
    const size_t nth = req.at("nth").get<size_t>();
    if (nth >= items.size())
        throw std::runtime_error("nth out of range");
    std::nth_element(items.begin(), items.begin() + nth, items.end(),
                     [](const Item &a, const Item &b) { return a.key < b.key; });
    json ids = json::array();
    for (const Item &it : items)
        ids.push_back(it.id);
    return {{"ids", std::move(ids)}, {"nth_id", items[nth].id}};
}

static json admesh_repair_model(const json &req) {
    const TriangleMesh mesh = load_model_mesh(req.at("path").get<std::string>());
    json vertices = json::array();
    for (const stl_vertex &v : mesh.its.vertices)
        vertices.push_back({v.x(), v.y(), v.z()});
    json indices = json::array();
    for (const stl_triangle_vertex_indices &f : mesh.its.indices)
        indices.push_back({f.x(), f.y(), f.z()});
    const TriangleMeshStats &st = mesh.stats();
    json stats = {
        {"number_of_facets", st.number_of_facets},
        {"number_of_vertices", mesh.its.vertices.size()},
        {"number_of_parts", st.number_of_parts},
        {"open_edges", st.open_edges},
        {"volume", st.volume},
        {"min", {st.min.x(), st.min.y(), st.min.z()}},
        {"max", {st.max.x(), st.max.y(), st.max.z()}},
        {"size", {st.size.x(), st.size.y(), st.size.z()}},
        {"repaired_errors", {
            {"edges_fixed", st.repaired_errors.edges_fixed},
            {"degenerate_facets", st.repaired_errors.degenerate_facets},
            {"facets_removed", st.repaired_errors.facets_removed},
            {"facets_reversed", st.repaired_errors.facets_reversed},
            {"backwards_edges", st.repaired_errors.backwards_edges}
        }}
    };
    return {{"vertices", std::move(vertices)}, {"indices", std::move(indices)}, {"stats", std::move(stats)}};
}

static json slice_model(const json &req) {
    const TriangleMesh mesh = load_model_mesh(req.at("path").get<std::string>());
    MeshSlicingParams params;
    params.mode = static_cast<MeshSlicingParams::SlicingMode>(req.value("mode", 0));
    json slices = json::array();
    for (const auto &zj : req.at("zs")) {
        const float z = zj.get<float>();
        slices.push_back({{"z", z}, {"polygons", polygons_json(slice_mesh(mesh.its, z, params))}});
    }
    return {{"slices", std::move(slices)}};
}

static json unordered_map_ops(const json &req) {
    const std::string key_type = req.at("key_type");
    if (key_type == "int") {
        std::unordered_map<int, int> m;
        for (const auto &op : req.at("ops")) {
            const std::string kind = op.at("op");
            if (kind == "insert") m.emplace(op.at("key").get<int>(), op.value("value", 0));
            else if (kind == "erase") m.erase(op.at("key").get<int>());
            else if (kind == "reserve") m.reserve(op.at("n").get<size_t>());
            else throw std::runtime_error("unknown op: " + kind);
        }
        json keys = json::array();
        for (const auto &kv : m) keys.push_back(kv.first);
        return {{"bucket_count", m.bucket_count()}, {"keys", std::move(keys)}};
    }
    if (key_type == "string") {
        std::unordered_map<std::string, int> m;
        for (const auto &op : req.at("ops")) {
            const std::string kind = op.at("op");
            if (kind == "insert") m.emplace(op.at("key").get<std::string>(), op.value("value", 0));
            else if (kind == "erase") m.erase(op.at("key").get<std::string>());
            else if (kind == "reserve") m.reserve(op.at("n").get<size_t>());
            else throw std::runtime_error("unknown op: " + kind);
        }
        json keys = json::array();
        for (const auto &kv : m) keys.push_back(kv.first);
        return {{"bucket_count", m.bucket_count()}, {"keys", std::move(keys)}};
    }
    if (key_type == "point") {
        std::unordered_map<Point, int, PointHash> m;
        for (const auto &op : req.at("ops")) {
            const std::string kind = op.at("op");
            if (kind == "insert") {
                const auto &k = op.at("key");
                m.emplace(Point(k[0].get<coord_t>(), k[1].get<coord_t>()), op.value("value", 0));
            } else if (kind == "erase") {
                const auto &k = op.at("key");
                m.erase(Point(k[0].get<coord_t>(), k[1].get<coord_t>()));
            } else if (kind == "reserve") {
                m.reserve(op.at("n").get<size_t>());
            } else {
                throw std::runtime_error("unknown op: " + kind);
            }
        }
        json keys = json::array();
        for (const auto &kv : m) keys.push_back({kv.first.x(), kv.first.y()});
        return {{"bucket_count", m.bucket_count()}, {"keys", std::move(keys)}};
    }
    throw std::runtime_error("unknown key_type: " + key_type);
}

static json sort_items(const json &req) {
    struct Item { double key; int id; };
    std::vector<Item> items;
    for (const auto &it : req.at("items")) items.push_back({it.at("key").get<double>(), it.at("id").get<int>()});
    std::sort(items.begin(), items.end(), [](const Item &a, const Item &b) { return a.key < b.key; });
    json ids = json::array();
    for (const Item &it : items) ids.push_back(it.id);
    return {{"ids", ids}};
}

int main() {
    try {
        json req;
        std::cin >> req;
        const std::string fn = req.at("fn");
        json out;
        if (fn == "clipper_offset") out = clipper_offset(req);
        else if (fn == "clipper_boolean") out = clipper_boolean(req);
        else if (fn == "slice") out = slice(req);
        else if (fn == "voronoi") out = voronoi(req);
        else if (fn == "arachne_walls") out = arachne_walls(req);
        else if (fn == "fill_pattern") out = fill_pattern(req);
        else if (fn == "sort") out = sort_items(req);
        else if (fn == "nth_element") out = nth_element_items(req);
        else if (fn == "admesh_repair") out = admesh_repair_model(req);
        else if (fn == "slice_model") out = slice_model(req);
        else if (fn == "unordered_map") out = unordered_map_ops(req);
        else throw std::runtime_error("unknown fn");
        std::cout << out.dump() << '\n';
    } catch (const std::exception &e) {
        std::cout << json{{"error", e.what()}}.dump() << '\n';
        return 1;
    }
    return 0;
}
