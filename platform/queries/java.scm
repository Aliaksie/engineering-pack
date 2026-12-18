; Java syntax evidence. Method names are not resolved call targets; a method declaration's target
; is its parameter types and a call's target its receiver and argument shapes as written.
(class_declaration name: (_) @name) @declares.type
(interface_declaration name: (_) @name) @declares.type
(enum_declaration name: (_) @name) @declares.type
(record_declaration name: (_) @name) @declares.type
(annotation_type_declaration name: (_) @name) @declares.type
(method_declaration name: (_) @name) @declares.method @container
(constructor_declaration name: (_) @name) @declares.constructor @container
(compact_constructor_declaration name: (_) @name) @declares.constructor @container

; A local or anonymous type's initializer is not an invocation by the outer method.
(class_body) @boundary
(enum_body) @boundary
(interface_body) @boundary
(annotation_type_body) @boundary

(method_invocation name: (_) @name) @invokes
; `Type::method`, `obj::method`, `this::method` pass the method; `Type::new` names none.
(method_reference "::" (identifier) @name) @references

((import_declaration) @imports.static (#has? @imports.static "static"))
((import_declaration) @imports (#not-has? @imports "static"))

(package_declaration [(identifier) (scoped_identifier)] @name) @declares.package

; A variable written with its type; `var` is stored as written and stays untyped.
(field_declaration type: (_) @target
  declarator: (variable_declarator name: (identifier) @name)) @types.field
(formal_parameter type: (_) @target name: (identifier) @name) @types.parameter
(local_variable_declaration type: (_) @target
  declarator: (variable_declarator name: (identifier) @name)) @types.local
(enhanced_for_statement type: (_) @target name: (identifier) @name) @types.local
(resource type: (_) @target name: (identifier) @name) @types.local
(catch_formal_parameter (catch_type) @target name: (identifier) @name) @types.local
; Where a local is visible: the block, loop, `try`, `catch` or lambda that declares it.
(block (local_variable_declaration)) @scope
(switch_block_statement_group (local_variable_declaration)) @scope
(for_statement init: (local_variable_declaration)) @scope
(enhanced_for_statement) @scope
(try_with_resources_statement) @scope
(catch_clause) @scope
(lambda_expression) @scope
; A lambda parameter's type is inferred: it is cited so it is not mistaken for a field.
(lambda_expression parameters: (identifier) @name @target) @types.lambda
(lambda_expression parameters: (inferred_parameters (identifier) @name @target)) @types.lambda

; Each supertype as written: `implements A, b.B` cites A and b.B.
(super_interfaces (type_list (_) @name @target @implements))
(extends_interfaces (type_list (_) @name @target @extends))
(superclass (_) @name @target @extends)

; `new Store() { ... }`: its methods belong to an unnamed type, not the type around it.
(object_creation_expression type: (_) @name (class_body)) @anonymous
