#include <filesystem>
#include <fstream>
#include <iostream>
#include <string>
#include <vector>
#include <algorithm>
namespace fs = std::filesystem;
int main() {
    std::error_code ec;
    fs::path root = fs::current_path(ec) / "stl_fs2";
    fs::remove_all(root, ec);
    fs::create_directories(root / "a" / "b", ec);
    { std::ofstream f((root / "a" / "x.txt").string()); f << "hello"; }
    { std::ofstream f((root / "a" / "b" / "y.txt").string()); f << "world"; }
    std::cout << "exists=" << fs::exists(root / "a" / "x.txt", ec) << " size=" << fs::file_size(root / "a" / "x.txt", ec) << "\n";
    std::cout << "dir=" << fs::is_directory(root / "a", ec) << " reg=" << fs::is_regular_file(root / "a" / "x.txt", ec) << "\n";
    std::cout << "parent=" << fs::path(root / "a" / "x.txt").parent_path().filename().string() << " stem=" << fs::path("foo.bar.txt").stem().string() << "\n";
    std::cout << "abs=" << fs::path("stl_fs2").is_absolute() << " rel=" << fs::path(root / "a").is_relative() << "\n";
    // relative()
    std::cout << "relative=" << fs::relative(root / "a" / "b" / "y.txt", root, ec).generic_string() << "\n";
    // recursive_directory_iterator
    std::vector<std::string> names;
    for (auto& e : fs::recursive_directory_iterator(root, ec)) names.push_back(e.path().filename().string());
    std::sort(names.begin(), names.end());
    std::string j; for (auto& n : names) j += n + ",";
    std::cout << "rec=" << j << "\n";
    // copy_file, rename, resize
    fs::copy_file(root / "a" / "x.txt", root / "a" / "z.txt", ec);
    std::cout << "copy=" << fs::exists(root / "a" / "z.txt", ec) << "\n";
    fs::rename(root / "a" / "z.txt", root / "a" / "w.txt", ec);
    std::cout << "rename=" << fs::exists(root / "a" / "w.txt", ec) << "\n";
    fs::resize_file(root / "a" / "w.txt", 2, ec);
    std::cout << "resize=" << fs::file_size(root / "a" / "w.txt", ec) << "\n";
    // temp dir & canonical
    std::cout << "temp_nonempty=" << !fs::temp_directory_path(ec).empty() << " canon=" << fs::weakly_canonical(root, ec).filename().string() << "\n";
    fs::remove_all(root, ec);
    std::cout << "removed=" << (!fs::exists(root, ec)) << "\n";
    return 0;
}
