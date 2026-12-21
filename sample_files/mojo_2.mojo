comptime MAX_SIZE = 10


fn greet(name: String) raises -> String:
    return "hello " + name


struct Point[T: Copy]:
    var x: T
    var y: T
    var z: T

    fn __init__(out self, x: T, y: T, z: T):
        self.x = x
        self.y = y
        self.z = z

    fn norm(self) -> T:
        return self.x + self.y + self.z
