// MSVC C++20 STL breadth (/MD): filesystem, chrono, regex, random,
// shared_mutex, async/future, iostream formatting, locale initialization.
#include <filesystem>
#include <chrono>
#include <regex>
#include <random>
#include <thread>
#include <mutex>
#include <shared_mutex>
#include <future>
#include <iostream>
#include <iomanip>
#include <sstream>
#include <string>
#include <vector>
#include <algorithm>
#include <numeric>

int main() {
    std::error_code ec;
    bool root_exists = std::filesystem::exists("C:\\", ec);
    auto now = std::chrono::system_clock::now();
    bool time_ok = now.time_since_epoch().count() > 0;
    std::regex r("a+b");
    bool re1 = std::regex_match("aaab", r);
    bool re2 = std::regex_match("b", r);
    std::mt19937 g(12345);
    unsigned v1 = g(), v2 = g();
    std::mutex mx;
    std::shared_mutex sm;
    { std::unique_lock<std::shared_mutex> l(sm); }
    int shared = 0;
    std::thread t([&] { std::lock_guard<std::mutex> l(mx); shared = 41; });
    t.join();
    shared += 1;
    auto fut = std::async(std::launch::deferred, [] { return 7; });
    int av = fut.get();
    std::ostringstream os;
    os << std::hex << 255 << "|" << std::dec << std::setw(4) << std::setfill('0') << 7 << "|" << 3.5;
    std::string s = os.str();
    std::vector<int> xs{5, 1, 4, 2, 3};
    std::sort(xs.begin(), xs.end());
    int sum = std::accumulate(xs.begin(), xs.end(), 0);
    std::cout << "stl20 root=" << (root_exists ? 1 : 0) << " time=" << (time_ok ? 1 : 0)
              << " re=" << (re1 ? 1 : 0) << (re2 ? 1 : 0)
              << " rnd=" << (v1 != v2 ? 1 : 0)
              << " shared=" << shared << " async=" << av
              << " fmt=" << s << " sum=" << sum << std::endl;
    return 0;
}
