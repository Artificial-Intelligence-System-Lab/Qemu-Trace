let project_name = variable::get("project-name");
let camel_case = to_upper_camel_case(project_name);
variable::set("struct-name", camel_case);
variable::set("project-name", to_snake_case(project_name));
