// MSVC C++ runtime contract (clang-cl /MT): STL containers, iostream,
// threads/mutex/condition_variable, exceptions, filesystem, TLS.
#include <string>
#include <vector>
#include <map>
#include <set>
#include <unordered_map>
#include <algorithm>
#include <cstdio>
#include <sstream>
#include <iostream>
#include <fstream>
#include <exception>
#include <stdexcept>
#include <thread>
#include <mutex>
#include <condition_variable>
#include <chrono>
#include <filesystem>
#include <memory>
#include <functional>
#include <numeric>

__declspec(thread) int tls_counter = 40;
static __declspec(thread) int tls_dyn;

int main() {
    tls_counter += 1; tls_dyn = 5;
    std::string s = "hello"; s += " world"; s = s.substr(0, 5);
    std::wstring ws = L"wide"; ws += L"str";
    std::vector<int> v{5, 3, 1, 4, 2}; std::sort(v.begin(), v.end());
    std::map<std::string, int> m; m["a"] = 1; m["b"] = 2;
    std::set<int> st{1, 2, 3};
    std::unordered_map<std::string, int> um; um["x"] = 9;
    std::ostringstream os; os << s << ":" << v[0] << m["b"] << um["x"] << ws.size();
    std::stringstream ss("12 34"); int a = 0, b = 0; ss >> a >> b;
    std::mutex mx; std::condition_variable cv; int tc = 0;
    std::thread t([&] {
        std::lock_guard<std::mutex> g(mx); tc = 7; cv.notify_one();
    });
    { std::unique_lock<std::mutex> lk(mx); cv.wait(lk, [&] { return tc == 7; }); }
    t.join();
    auto p = std::make_shared<std::string>("shared");
    std::function<int(int)> fn = [](int x) { return x * 2; };
    int caught = 0;
    try { throw std::runtime_error("boom"); }
    catch (const std::exception& e) { caught = (e.what()[0] == 'b') ? 1 : 0; }
    std::error_code ec; bool ex = std::filesystem::exists("/tmp", ec);
    // Mutex contention: t2 holds mx2 (sets tc2=9) and sleeps; main blocks on
    // mx2 until t2 releases, then increments to 10.
    std::mutex mx2; std::condition_variable cv2; bool started = false; int tc2 = 0;
    std::thread t2([&] {
        std::lock_guard<std::mutex> g(mx2);
        tc2 = 9;
        started = true; cv2.notify_one();
        std::this_thread::sleep_for(std::chrono::milliseconds(30));
    });
    { std::unique_lock<std::mutex> lk(mx2); cv2.wait(lk, [&] { return started; }); }
    tc2 += 1;
    t2.join();
    printf("std=%s a=%d sum=%d tc=%d p=%s fn=%d ex=%d caught=%d tc2=%d tls=%d/%d\n",
           os.str().c_str(), a, std::accumulate(v.begin(), v.end(), 0), tc,
           p->c_str(), fn(21), ex ? 1 : 0, caught, tc2, tls_counter, tls_dyn);
    return 0;
}
