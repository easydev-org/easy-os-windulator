/* C++ runtime surface: new/delete, std::string/vector, exceptions, RTTI. */
#include <string>
#include <vector>
#include <stdexcept>
#include <cstdio>

int main() {
    std::vector<std::string> v;
    v.push_back("a"); v.push_back("b");
    try { throw std::runtime_error("x"); }
    catch (const std::exception& e) { printf("%s\n", e.what()); }
    return (int)v.size();
}
