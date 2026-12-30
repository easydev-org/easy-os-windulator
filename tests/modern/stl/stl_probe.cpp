#include <iostream>
#include <regex>
#include <future>
#include <thread>
#include <filesystem>
#include <shared_mutex>
#include <condition_variable>
#include <mutex>
#include <random>
#include <codecvt>
#include <locale>
#include <string>
#include <vector>
#include <chrono>
int main() {
    // regex
    std::regex re("([a-z]+)-([0-9]+)");
    std::smatch m; std::string s = "abc-123";
    bool ok = std::regex_match(s, m, re);
    std::cout << "re=" << ok << ":" << (ok ? m[1].str() : "") << ":" << (ok ? m[2].str() : "") << "\n";
    std::string rep = std::regex_replace(std::string("x1y22"), std::regex("[0-9]+"), "#");
    std::cout << "rep=" << rep << "\n";
    // async/future
    auto fut = std::async(std::launch::async, []{ return 6 * 7; });
    std::cout << "async=" << fut.get() << "\n";
    std::promise<int> pr; auto f2 = pr.get_future(); std::thread t([&]{ pr.set_value(99); }); t.join();
    std::cout << "promise=" << f2.get() << "\n";
    // filesystem
    std::error_code ec; std::filesystem::path p = std::filesystem::temp_directory_path(ec);
    std::cout << "tmp_nonempty=" << (!p.empty()) << "\n";
    std::filesystem::create_directories("stl_dir/sub", ec);
    std::cout << "mkdir=" << std::filesystem::exists("stl_dir/sub", ec) << "\n";
    std::cout << "filename=" << std::filesystem::path("a/b/c.txt").filename().string() << " ext=" << std::filesystem::path("a/b/c.txt").extension().string() << "\n";
    std::filesystem::remove_all("stl_dir", ec);
    // shared_mutex + condition_variable_any
    std::shared_mutex sm; { std::shared_lock<std::shared_mutex> lk(sm); } { std::unique_lock<std::shared_mutex> lk(sm); }
    std::mutex mu; std::condition_variable_any cv; bool ready = false;
    std::thread w([&]{ std::lock_guard<std::mutex> lk(mu); ready = true; cv.notify_one(); });
    { std::unique_lock<std::mutex> lk(mu); cv.wait(lk, [&]{ return ready; }); }
    w.join();
    std::cout << "sync=ok\n";
    // random
    std::mt19937 gen(42); std::uniform_int_distribution<int> d(1, 6);
    int r = d(gen); std::cout << "rnd_in_range=" << (r >= 1 && r <= 6) << "\n";
    // codecvt
    std::wstring_convert<std::codecvt_utf8_utf16<wchar_t>> conv;
    std::string u8 = conv.to_bytes(L"h\u00e9llo");
    std::wstring back = conv.from_bytes(u8);
    std::cout << "codecvt=" << (u8.size() == 6 && back == L"h\u00e9llo") << " len=" << u8.size() << "\n";
    return 0;
}
