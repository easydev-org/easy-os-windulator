// MSVC C++20 std::fstream breadth (/MD): ofstream write, ifstream read,
// binary round-trip, append mode.
#include <fstream>
#include <iostream>
#include <string>
#include <cstdio>
#include <filesystem>
#include <vector>
#include <algorithm>
int main() {
    { std::ofstream f("fs_a.txt"); f << "hello-fs"; }
    { std::ofstream f("fs_a.txt", std::ios::app); f << "+more"; }
    std::string content;
    { std::ifstream in("fs_a.txt"); std::getline(in, content); }
    std::string bin;
    { std::ofstream f("fs_b.bin", std::ios::binary); f.write("BIN123", 6); }
    { std::ifstream f("fs_b.bin", std::ios::binary); char buf[16] = {0}; f.read(buf, 6); bin = buf; }
    FILE* fp = std::fopen("fs_a.txt", "rb"); long sz = 0;
    if (fp) { std::fseek(fp, 0, SEEK_END); sz = std::ftell(fp); std::fclose(fp); }
    // std::filesystem: exists/file_size/remove on plain relative paths (no
    // directory_iterator: that needs FindFirstFileExW details we do not have).
    std::error_code ec;
    std::filesystem::path fp2 = "fs_a.txt";
    bool fex = std::filesystem::exists(fp2, ec);
    auto fsz = std::filesystem::file_size(fp2, ec);
    bool fremoved = std::filesystem::remove(std::filesystem::path("fs_a.txt"), ec);
    // directory_iterator: create a dir with two files, list them, remove them
    // and the directory.
    std::filesystem::create_directories("fs_dir", ec);
    { std::ofstream f("fs_dir/a.txt"); f << "a"; }
    { std::ofstream f("fs_dir/b.txt"); f << "b"; }
    std::vector<std::string> names;
    for (auto& e : std::filesystem::directory_iterator("fs_dir", ec)) names.push_back(e.path().filename().string());
    std::sort(names.begin(), names.end());
    std::string joined;
    for (auto& n : names) joined += n + ",";
    bool d1 = std::filesystem::remove(std::filesystem::path("fs_dir/a.txt"), ec);
    bool d2 = std::filesystem::remove(std::filesystem::path("fs_dir/b.txt"), ec);
    bool d3 = std::filesystem::remove(std::filesystem::path("fs_dir"), ec);
    std::cout << "fs content=" << content << " bin=" << bin << " size=" << sz
              << " fex=" << (fex ? 1 : 0) << " fsz=" << fsz << " fremoved=" << (fremoved ? 1 : 0)
              << " names=" << joined << " dirrm=" << (d1 && d2 && d3 ? 1 : 0) << std::endl;
    return 0;
}
