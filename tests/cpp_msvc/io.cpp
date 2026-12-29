#include <cstdio>
#include <sstream>
#include <iostream>
#include <fstream>
#include <cstdlib>
int main(int argc, char** argv) {
    std::ostringstream os; os << "val=" << 42 << " neg=" << -7;
    std::cout << "cout " << os.str() << std::endl;
    const char *io_path = std::getenv("WINDULATOR_CPP_IO");
    if (!io_path || !*io_path) io_path = "windulator_cpp_io.txt";
    std::ofstream f(io_path);
    f << "file line " << argc;
    f.close();
    std::ifstream in(io_path);
    std::string line; std::getline(in, line);
    printf("in=%s argv0=%d\n", line.c_str(), argv[0][0] != 0);
    return 0;
}
